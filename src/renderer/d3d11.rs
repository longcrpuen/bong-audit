use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::copy_nonoverlapping;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{DXGI_STATUS_OCCLUDED, HMODULE, HWND, RECT, S_FALSE, S_OK};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER,
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER,
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX,
    D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_ALWAYS,
    D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_SINGLETHREADED, D3D11_CULL_NONE, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_FLOAT32_MAX,
    D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_QUERY_DATA_TIMESTAMP_DISJOINT, D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP,
    D3D11_QUERY_TIMESTAMP_DISJOINT, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_SRV,
    D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC,
    D3D11_USAGE_IMMUTABLE, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer,
    ID3D11Device,
    ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11Query,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT,
    DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_GPU_PREFERENCE,
    DXGI_GPU_PREFERENCE_MINIMUM_POWER,
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIAdapter, IDXGIAdapter1, IDXGIDevice1, IDXGIDevice3, IDXGIFactory2, IDXGIFactory6,
    IDXGISwapChain1,
};
use windows::core::{Interface, PCSTR};

use crate::ui::classic::backdrop::KawarpRequest;
use crate::ui::classic::preset::FrostedGlassRequest;

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for egui D3D11 quad rendering.
// Source HLSL: ScreenSize cbuffer(b0), VsIn(POSITION, TEXCOORD0, COLOR0) -> NDC,
// PsIn -> tex0.Sample(samp0, uv) * color.
const VS_DXBC: &[u8] = include_bytes!("shaders/vs.cso");
const PS_DXBC: &[u8] = include_bytes!("shaders/ps.cso");

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for half-res 3-level Dual Kawase frosted glass
// ported from `ytm-rs` (`src/renderer/shaders/glass_*.hlsl`, levels 1/2 -> 1/4 -> 1/8):
// - glass_vs: fullscreen-viewport triangle via SV_VertexID (top-left UV 0..1).
// - glass_blit_ps: clamped bilinear blit/downsample (sub-rect copy -> level 0, or half-res Kawarp -> backbuffer).
// - glass_down_ps: 5-tap Dual Kawase downsample `(center * 4 + 4 diagonals) / 8` with `u_lim` clamp.
// - glass_up_ps: 8-tap Dual Kawase tent upsample `/ 12` with `u_lim` clamp.
// - glass_show_ps: saturate, contrast, bright, AA rounded-rect SDF, bottom fade, horizontal feather, premultiplied alpha.
const GLASS_VS_DXBC: &[u8] = include_bytes!("shaders/glass_vs.cso");
const GLASS_BLIT_PS_DXBC: &[u8] = include_bytes!("shaders/glass_blit_ps.cso");
const GLASS_DOWN_PS_DXBC: &[u8] = include_bytes!("shaders/glass_down_ps.cso");
const GLASS_UP_PS_DXBC: &[u8] = include_bytes!("shaders/glass_up_ps.cso");
const GLASS_SHOW_PS_DXBC: &[u8] = include_bytes!("shaders/glass_show_ps.cso");

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for quarter-res 64x64 procedural Kawarp backdrop.
const KAWARP_VS_DXBC: &[u8] = include_bytes!("shaders/kawarp_vs.cso");
const KAWARP_PS_DXBC: &[u8] = include_bytes!("shaders/kawarp_ps.cso");
const KAWARP_GRID: u32 = 64;
const KAWARP_VERTEX_COUNT: u32 = KAWARP_GRID * KAWARP_GRID * 6;
pub(crate) const KAWARP_REDRAW_INTERVAL: Duration = Duration::from_millis(55);
pub(crate) const GLASS_SCROLL_BLUR_INTERVAL: Duration = Duration::from_millis(42);

pub(crate) const GLASS_LEVELS: usize = 3;

/// Triple-buffered `FLIP_DISCARD` swapchain prevents DWM/iGPU backpressure stalls on 144 Hz displays.
pub(crate) const SWAPCHAIN_BUFFER_COUNT: u32 = 3;

/// Hard-lock integrated GPU 0 (`MINIMUM_POWER`) so Optimus never wakes discrete GPU 1 for PCIe copy Present.
pub(crate) const D3D11_GPU_PREFERENCE: DXGI_GPU_PREFERENCE = DXGI_GPU_PREFERENCE_MINIMUM_POWER;

const GPU_PROF_RING_LEN: usize = 4;
const GPU_PROF_MAX_SPANS: usize = 8;

/// Opt-in D3D11 GPU timestamp profiler gate (`BONG_GPU_PROFILE=1`), read once per process.
pub fn gpu_profile_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("BONG_GPU_PROFILE").ok().as_deref() == Some("1"))
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct GpuFrameTimings {
    total_ms: f64,
    kawarp_ms: f64,
    glass_ms: f64,
    egui_ms: f64,
}

fn compute_gpu_frame_timings(
    disjoint: bool,
    frequency: u64,
    t_start: u64,
    t_end: u64,
    kawarp_spans: &[(u64, u64)],
    glass_spans: &[(u64, u64)],
) -> Option<GpuFrameTimings> {
    if disjoint || frequency == 0 {
        return None;
    }
    let tick_to_ms =
        |start: u64, end: u64| end.saturating_sub(start) as f64 / frequency as f64 * 1000.0;
    let total_ms = tick_to_ms(t_start, t_end);
    let kawarp_ms: f64 = kawarp_spans.iter().map(|&(s, e)| tick_to_ms(s, e)).sum();
    let glass_ms: f64 = glass_spans.iter().map(|&(s, e)| tick_to_ms(s, e)).sum();
    let egui_ms = (total_ms - kawarp_ms - glass_ms).max(0.0);
    Some(GpuFrameTimings {
        total_ms,
        kawarp_ms,
        glass_ms,
        egui_ms,
    })
}

enum QueryPoll<T> {
    Ready(T),
    NotReady,
    Error,
}

unsafe fn poll_query_data<T: Default>(
    context: &ID3D11DeviceContext,
    query: &ID3D11Query,
) -> QueryPoll<T> {
    let mut out = T::default();
    // Call raw COM vtable `GetData` directly because `windows::core::Result` collapses `S_FALSE` into `Ok(())`.
    let hr = unsafe {
        (context.vtable().GetData)(
            context.as_raw(),
            query.as_raw(),
            (&mut out as *mut T).cast::<c_void>(),
            size_of::<T>() as u32,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    };
    if hr == S_OK {
        QueryPoll::Ready(out)
    } else if hr == S_FALSE {
        QueryPoll::NotReady
    } else {
        QueryPoll::Error
    }
}

struct GpuQuerySlot {
    disjoint: ID3D11Query,
    t_start: ID3D11Query,
    t_end: ID3D11Query,
    kawarp_spans: [(ID3D11Query, ID3D11Query); GPU_PROF_MAX_SPANS],
    glass_spans: [(ID3D11Query, ID3D11Query); GPU_PROF_MAX_SPANS],
    in_flight: bool,
    kawarp_span_count: usize,
    glass_span_count: usize,
}

impl GpuQuerySlot {
    unsafe fn new(device: &ID3D11Device) -> Result<Self, D3d11Error> {
        let mk_query = |kind| -> Result<ID3D11Query, D3d11Error> {
            let desc = D3D11_QUERY_DESC {
                Query: kind,
                MiscFlags: 0,
            };
            let mut q = None;
            unsafe { device.CreateQuery(&desc, Some(&mut q))? };
            q.ok_or(D3d11Error::EmptySwapChain)
        };
        let mk_span = || -> Result<(ID3D11Query, ID3D11Query), D3d11Error> {
            Ok((
                mk_query(D3D11_QUERY_TIMESTAMP)?,
                mk_query(D3D11_QUERY_TIMESTAMP)?,
            ))
        };
        Ok(Self {
            disjoint: mk_query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            t_start: mk_query(D3D11_QUERY_TIMESTAMP)?,
            t_end: mk_query(D3D11_QUERY_TIMESTAMP)?,
            kawarp_spans: [
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
            ],
            glass_spans: [
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
                mk_span()?,
            ],
            in_flight: false,
            kawarp_span_count: 0,
            glass_span_count: 0,
        })
    }

    unsafe fn try_resolve(
        &self,
        context: &ID3D11DeviceContext,
    ) -> QueryPoll<Option<GpuFrameTimings>> {
        let disjoint = match unsafe {
            poll_query_data::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(context, &self.disjoint)
        } {
            QueryPoll::Ready(d) => d,
            QueryPoll::NotReady => return QueryPoll::NotReady,
            QueryPoll::Error => return QueryPoll::Error,
        };
        if disjoint.Disjoint.as_bool() || disjoint.Frequency == 0 {
            return QueryPoll::Ready(None);
        }
        let t_start = match unsafe { poll_query_data::<u64>(context, &self.t_start) } {
            QueryPoll::Ready(v) => v,
            QueryPoll::NotReady => return QueryPoll::NotReady,
            QueryPoll::Error => return QueryPoll::Error,
        };
        let t_end = match unsafe { poll_query_data::<u64>(context, &self.t_end) } {
            QueryPoll::Ready(v) => v,
            QueryPoll::NotReady => return QueryPoll::NotReady,
            QueryPoll::Error => return QueryPoll::Error,
        };

        let mut kawarp_ticks = [(0u64, 0u64); GPU_PROF_MAX_SPANS];
        for (dst, (qs, qe)) in kawarp_ticks
            .iter_mut()
            .zip(self.kawarp_spans.iter())
            .take(self.kawarp_span_count)
        {
            let s = match unsafe { poll_query_data::<u64>(context, qs) } {
                QueryPoll::Ready(v) => v,
                QueryPoll::NotReady => return QueryPoll::NotReady,
                QueryPoll::Error => return QueryPoll::Error,
            };
            let e = match unsafe { poll_query_data::<u64>(context, qe) } {
                QueryPoll::Ready(v) => v,
                QueryPoll::NotReady => return QueryPoll::NotReady,
                QueryPoll::Error => return QueryPoll::Error,
            };
            *dst = (s, e);
        }

        let mut glass_ticks = [(0u64, 0u64); GPU_PROF_MAX_SPANS];
        for (dst, (qs, qe)) in glass_ticks
            .iter_mut()
            .zip(self.glass_spans.iter())
            .take(self.glass_span_count)
        {
            let s = match unsafe { poll_query_data::<u64>(context, qs) } {
                QueryPoll::Ready(v) => v,
                QueryPoll::NotReady => return QueryPoll::NotReady,
                QueryPoll::Error => return QueryPoll::Error,
            };
            let e = match unsafe { poll_query_data::<u64>(context, qe) } {
                QueryPoll::Ready(v) => v,
                QueryPoll::NotReady => return QueryPoll::NotReady,
                QueryPoll::Error => return QueryPoll::Error,
            };
            *dst = (s, e);
        }

        QueryPoll::Ready(compute_gpu_frame_timings(
            false,
            disjoint.Frequency,
            t_start,
            t_end,
            &kawarp_ticks[..self.kawarp_span_count],
            &glass_ticks[..self.glass_span_count],
        ))
    }
}

struct FrameCounters {
    draw_calls: u64,
    vertices: u64,
    tex_uploads: u64,
    kawarp_full: u64,
    kawarp_blit: u64,
    glass_ops: u64,
    glass_kpx: f64,
    cpu_render_ms: f64,
    present_ms: f64,
}

struct GpuProfiler {
    slots: [GpuQuerySlot; GPU_PROF_RING_LEN],
    write_idx: usize,
    pace_mode: &'static str,
    window_start: Instant,
    frames: u64,
    mode_counts: Vec<(&'static str, u32)>,
    draw_calls_sum: u64,
    vertices_sum: u64,
    tex_uploads_sum: u64,
    kawarp_full_sum: u64,
    kawarp_blit_sum: u64,
    glass_ops_sum: u64,
    glass_kpx_sum: f64,
    cpu_render_sum_ms: f64,
    present_sum_ms: f64,
    gpu_samples: u64,
    gpu_total_sum_ms: f64,
    gpu_egui_sum_ms: f64,
    gpu_kawarp_sum_ms: f64,
    gpu_glass_sum_ms: f64,
    gpu_max_ms: f64,
}

impl GpuProfiler {
    unsafe fn new(device: &ID3D11Device) -> Result<Self, D3d11Error> {
        Ok(Self {
            slots: [
                unsafe { GpuQuerySlot::new(device)? },
                unsafe { GpuQuerySlot::new(device)? },
                unsafe { GpuQuerySlot::new(device)? },
                unsafe { GpuQuerySlot::new(device)? },
            ],
            write_idx: 0,
            pace_mode: "Ui",
            window_start: Instant::now(),
            frames: 0,
            mode_counts: Vec::with_capacity(4),
            draw_calls_sum: 0,
            vertices_sum: 0,
            tex_uploads_sum: 0,
            kawarp_full_sum: 0,
            kawarp_blit_sum: 0,
            glass_ops_sum: 0,
            glass_kpx_sum: 0.0,
            cpu_render_sum_ms: 0.0,
            present_sum_ms: 0.0,
            gpu_samples: 0,
            gpu_total_sum_ms: 0.0,
            gpu_egui_sum_ms: 0.0,
            gpu_kawarp_sum_ms: 0.0,
            gpu_glass_sum_ms: 0.0,
            gpu_max_ms: 0.0,
        })
    }

    fn reset(&mut self) {
        for slot in &mut self.slots {
            slot.in_flight = false;
            slot.kawarp_span_count = 0;
            slot.glass_span_count = 0;
        }
        self.write_idx = 0;
        self.reset_accumulators(Instant::now());
    }

    fn reset_accumulators(&mut self, now: Instant) {
        self.window_start = now;
        self.frames = 0;
        self.mode_counts.clear();
        self.draw_calls_sum = 0;
        self.vertices_sum = 0;
        self.tex_uploads_sum = 0;
        self.kawarp_full_sum = 0;
        self.kawarp_blit_sum = 0;
        self.glass_ops_sum = 0;
        self.glass_kpx_sum = 0.0;
        self.cpu_render_sum_ms = 0.0;
        self.present_sum_ms = 0.0;
        self.gpu_samples = 0;
        self.gpu_total_sum_ms = 0.0;
        self.gpu_egui_sum_ms = 0.0;
        self.gpu_kawarp_sum_ms = 0.0;
        self.gpu_glass_sum_ms = 0.0;
        self.gpu_max_ms = 0.0;
    }

    unsafe fn drain_ready(&mut self, context: &ID3D11DeviceContext) {
        for offset in 0..GPU_PROF_RING_LEN {
            let idx = (self.write_idx + offset) % GPU_PROF_RING_LEN;
            if !self.slots[idx].in_flight {
                continue;
            }
            match unsafe { self.slots[idx].try_resolve(context) } {
                QueryPoll::Ready(Some(t)) => {
                    self.gpu_samples += 1;
                    self.gpu_total_sum_ms += t.total_ms;
                    self.gpu_egui_sum_ms += t.egui_ms;
                    self.gpu_kawarp_sum_ms += t.kawarp_ms;
                    self.gpu_glass_sum_ms += t.glass_ms;
                    if t.total_ms > self.gpu_max_ms {
                        self.gpu_max_ms = t.total_ms;
                    }
                    self.slots[idx].in_flight = false;
                }
                QueryPoll::Ready(None) | QueryPoll::Error => {
                    self.slots[idx].in_flight = false;
                }
                QueryPoll::NotReady => break,
            }
        }
    }

    unsafe fn begin_frame(&mut self, context: &ID3D11DeviceContext) -> Option<usize> {
        unsafe { self.drain_ready(context) };
        let idx = self.write_idx;
        if self.slots[idx].in_flight {
            return None;
        }
        let slot = &mut self.slots[idx];
        slot.kawarp_span_count = 0;
        slot.glass_span_count = 0;
        unsafe {
            context.Begin(&slot.disjoint);
            context.End(&slot.t_start);
        }
        Some(idx)
    }

    unsafe fn end_frame(&mut self, context: &ID3D11DeviceContext, slot_idx: usize, commit: bool) {
        let slot = &mut self.slots[slot_idx];
        unsafe {
            if commit {
                context.End(&slot.t_end);
            }
            context.End(&slot.disjoint);
        }
        if commit {
            slot.in_flight = true;
            self.write_idx = (slot_idx + 1) % GPU_PROF_RING_LEN;
        }
    }

    fn record_frame_and_maybe_report(&mut self, c: FrameCounters) {
        self.frames += 1;
        if let Some((_, count)) = self.mode_counts.iter_mut().find(|(m, _)| *m == self.pace_mode) {
            *count += 1;
        } else {
            self.mode_counts.push((self.pace_mode, 1));
        }
        self.draw_calls_sum += c.draw_calls;
        self.vertices_sum += c.vertices;
        self.tex_uploads_sum += c.tex_uploads;
        self.kawarp_full_sum += c.kawarp_full;
        self.kawarp_blit_sum += c.kawarp_blit;
        self.glass_ops_sum += c.glass_ops;
        self.glass_kpx_sum += c.glass_kpx;
        self.cpu_render_sum_ms += c.cpu_render_ms;
        self.present_sum_ms += c.present_ms;

        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.window_start).as_secs_f64();
        if elapsed < 1.0 || self.frames == 0 {
            return;
        }

        let frames_f = self.frames as f64;
        let fps = frames_f / elapsed;
        self.mode_counts.sort_by_key(|a| std::cmp::Reverse(a.1));
        let mut mode_str = String::new();
        for (i, (name, count)) in self.mode_counts.iter().enumerate() {
            if i > 0 {
                mode_str.push(',');
            }
            use std::fmt::Write as _;
            let _ = write!(mode_str, "{name}:{count}");
        }
        let gpu_div = self.gpu_samples.max(1) as f64;
        let gpu_avg = self.gpu_total_sum_ms / gpu_div;
        let egui_avg = self.gpu_egui_sum_ms / gpu_div;
        let kawarp_avg = self.gpu_kawarp_sum_ms / gpu_div;
        let glass_avg = self.gpu_glass_sum_ms / gpu_div;

        eprintln!(
            "[GPU-PROF] fps={fps:.1} mode={mode_str} | draws={:.1} verts={:.0} tex_up={} | kawarp=full:{}/blit:{} | glass={:.1}({:.1}kpx) | gpu_avg={gpu_avg:.2}ms (egui={egui_avg:.2}ms kawarp={kawarp_avg:.2}ms glass={glass_avg:.2}ms) gpu_max={:.2}ms | cpu={:.2}ms present={:.2}ms",
            self.draw_calls_sum as f64 / frames_f,
            self.vertices_sum as f64 / frames_f,
            self.tex_uploads_sum,
            self.kawarp_full_sum,
            self.kawarp_blit_sum,
            self.glass_ops_sum as f64 / frames_f,
            self.glass_kpx_sum / frames_f,
            self.gpu_max_ms,
            self.cpu_render_sum_ms / frames_f,
            self.present_sum_ms / frames_f,
        );
        self.reset_accumulators(now);
    }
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

#[derive(Debug, Clone, Copy)]
pub(crate) struct KawarpCacheState {
    pub tex_a: egui::TextureId,
    pub tex_b: egui::TextureId,
    pub pass_w: u32,
    pub pass_h: u32,
    pub blend: f32,
    pub intensity: f32,
    pub saturation: f32,
    pub dim: f32,
    pub contrast: f32,
    pub rotate: f32,
    pub alpha: f32,
    pub time: f32,
    pub scale: f32,
}

impl KawarpCacheState {
    fn structural_differs(&self, other: &Self) -> bool {
        let differs = |a: f32, b: f32| !a.is_finite() || !b.is_finite() || (a - b).abs() > 1e-4;
        self.tex_a != other.tex_a
            || self.tex_b != other.tex_b
            || self.pass_w != other.pass_w
            || self.pass_h != other.pass_h
            || differs(self.blend, other.blend)
            || differs(self.intensity, other.intensity)
            || differs(self.saturation, other.saturation)
            || differs(self.dim, other.dim)
            || differs(self.contrast, other.contrast)
            || differs(self.rotate, other.rotate)
            || differs(self.alpha, other.alpha)
    }
}

pub(crate) fn kawarp_needs_redraw(
    last_rendered_at: Option<Instant>,
    prev: Option<&KawarpCacheState>,
    next: &KawarpCacheState,
    now: Instant,
) -> bool {
    let (Some(last_at), Some(prev)) = (last_rendered_at, prev) else {
        return true;
    };
    if prev.structural_differs(next) {
        return true;
    }
    let time_or_scale_changed = next.time != prev.time || next.scale != prev.scale;
    now.saturating_duration_since(last_at) >= KAWARP_REDRAW_INTERVAL && time_or_scale_changed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlassOpSignature {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub vp_left: i32,
    pub vp_top: i32,
    pub vp_w: i32,
    pub vp_h: i32,
    pub n: usize,
    pub offset_bits: u32,
    pub contained: bool,
}

impl GlassOpSignature {
    pub fn from_plan(plan: &KawasePlan, contained: bool) -> Self {
        Self {
            x0: plan.x0,
            y0: plan.y0,
            x1: plan.x1,
            y1: plan.y1,
            vp_left: plan.vp_left,
            vp_top: plan.vp_top,
            vp_w: plan.vp_w,
            vp_h: plan.vp_h,
            n: plan.n,
            offset_bits: plan.offset.to_bits(),
            contained,
        }
    }
}

pub(crate) fn glass_ops_have_level0_overlap(plans: &[KawasePlan]) -> bool {
    for i in 0..plans.len() {
        let (ax0, ay0, ax1, ay1) = plans[i].level_region(0);
        for plan_b in &plans[(i + 1)..] {
            let (bx0, by0, bx1, by1) = plan_b.level_region(0);
            if ax0 < bx1 && ax1 > bx0 && ay0 < by1 && ay1 > by0 {
                return true;
            }
        }
    }
    false
}

pub(crate) fn glass_blur_needs_refresh(
    scroll_active: bool,
    has_valid_cache: bool,
    ops_match_cache: bool,
    backdrop_matches_cache: bool,
    ops_have_overlap: bool,
    last_blur_at: Option<Instant>,
    now: Instant,
) -> bool {
    if !has_valid_cache || !ops_match_cache || ops_have_overlap {
        return true;
    }
    if backdrop_matches_cache {
        return false;
    }
    if !scroll_active {
        return true;
    }
    last_blur_at.is_none_or(|t| now.saturating_duration_since(t) >= GLASS_SCROLL_BLUR_INTERVAL)
}

#[inline]
fn fnv1a_u64(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

#[inline]
fn rects_intersect(a: RECT, x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
    a.left < x1 && a.right > x0 && a.top < y1 && a.bottom > y0
}

#[inline]
fn hash_texture_id(hash: &mut u64, id: egui::TextureId) {
    match id {
        egui::TextureId::Managed(n) => {
            fnv1a_u64(hash, &[0]);
            fnv1a_u64(hash, &n.to_le_bytes());
        }
        egui::TextureId::User(n) => {
            fnv1a_u64(hash, &[1]);
            fnv1a_u64(hash, &n.to_le_bytes());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_glass_backdrop_hash(
    clear_rgba: [f32; 4],
    screen_size: [u32; 2],
    ppp: f32,
    sig: GlassOpSignature,
    plan: KawasePlan,
    ops_before: &[RenderOp],
    vertices: &[GpuVertex],
    indices: &[u32],
    tex_gen: impl Fn(egui::TextureId) -> u64,
) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in clear_rgba {
        fnv1a_u64(&mut h, &c.to_bits().to_le_bytes());
    }
    fnv1a_u64(&mut h, &screen_size[0].to_le_bytes());
    fnv1a_u64(&mut h, &screen_size[1].to_le_bytes());
    fnv1a_u64(&mut h, &ppp.to_bits().to_le_bytes());
    fnv1a_u64(&mut h, &sig.x0.to_le_bytes());
    fnv1a_u64(&mut h, &sig.y0.to_le_bytes());
    fnv1a_u64(&mut h, &sig.x1.to_le_bytes());
    fnv1a_u64(&mut h, &sig.y1.to_le_bytes());
    fnv1a_u64(&mut h, &sig.n.to_le_bytes());
    fnv1a_u64(&mut h, &sig.offset_bits.to_le_bytes());
    fnv1a_u64(&mut h, &[u8::from(sig.contained)]);

    let inv_ppp = 1.0 / ppp.max(0.1);
    let gx0 = plan.x0 as f32 * inv_ppp;
    let gy0 = plan.y0 as f32 * inv_ppp;
    let gx1 = plan.x1 as f32 * inv_ppp;
    let gy1 = plan.y1 as f32 * inv_ppp;

    for op in ops_before {
        match op {
            RenderOp::Kawarp { req, scissor } => {
                if !rects_intersect(*scissor, plan.x0, plan.y0, plan.x1, plan.y1) {
                    continue;
                }
                fnv1a_u64(&mut h, &[1]);
                hash_texture_id(&mut h, req.tex_a);
                fnv1a_u64(&mut h, &tex_gen(req.tex_a).to_le_bytes());
                hash_texture_id(&mut h, req.tex_b);
                fnv1a_u64(&mut h, &tex_gen(req.tex_b).to_le_bytes());
                for v in [
                    req.rect.min.x,
                    req.rect.min.y,
                    req.rect.max.x,
                    req.rect.max.y,
                    req.blend,
                    req.time,
                    req.intensity,
                    req.scale,
                    req.saturation,
                    req.dim,
                    req.contrast,
                    req.dither,
                    req.rotate,
                    req.alpha,
                ] {
                    fnv1a_u64(&mut h, &v.to_bits().to_le_bytes());
                }
            }
            RenderOp::Draw(draw) => {
                if !rects_intersect(draw.scissor, plan.x0, plan.y0, plan.x1, plan.y1) {
                    continue;
                }
                let start = draw.index_start as usize;
                let end = start.saturating_add(draw.index_count as usize).min(indices.len());
                let Some(idx_slice) = indices.get(start..end) else {
                    continue;
                };
                let base = usize::try_from(draw.base_vertex).unwrap_or(0);
                let mut draw_header_hashed = false;
                for tri in idx_slice.as_chunks::<3>().0 {
                    let i0 = base.saturating_add(tri[0] as usize);
                    let i1 = base.saturating_add(tri[1] as usize);
                    let i2 = base.saturating_add(tri[2] as usize);
                    let (Some(v0), Some(v1), Some(v2)) =
                        (vertices.get(i0), vertices.get(i1), vertices.get(i2))
                    else {
                        continue;
                    };
                    let min_x = v0.pos[0].min(v1.pos[0]).min(v2.pos[0]);
                    let max_x = v0.pos[0].max(v1.pos[0]).max(v2.pos[0]);
                    if max_x <= gx0 || min_x >= gx1 {
                        continue;
                    }
                    let min_y = v0.pos[1].min(v1.pos[1]).min(v2.pos[1]);
                    let max_y = v0.pos[1].max(v1.pos[1]).max(v2.pos[1]);
                    if max_y <= gy0 || min_y >= gy1 {
                        continue;
                    }
                    if !draw_header_hashed {
                        draw_header_hashed = true;
                        fnv1a_u64(&mut h, &[2]);
                        hash_texture_id(&mut h, draw.texture_id);
                        fnv1a_u64(&mut h, &tex_gen(draw.texture_id).to_le_bytes());
                        fnv1a_u64(&mut h, &draw.scissor.left.to_le_bytes());
                        fnv1a_u64(&mut h, &draw.scissor.top.to_le_bytes());
                        fnv1a_u64(&mut h, &draw.scissor.right.to_le_bytes());
                        fnv1a_u64(&mut h, &draw.scissor.bottom.to_le_bytes());
                    }
                    for v in [v0, v1, v2] {
                        fnv1a_u64(&mut h, &v.pos[0].to_bits().to_le_bytes());
                        fnv1a_u64(&mut h, &v.pos[1].to_bits().to_le_bytes());
                        fnv1a_u64(&mut h, &v.uv[0].to_bits().to_le_bytes());
                        fnv1a_u64(&mut h, &v.uv[1].to_bits().to_le_bytes());
                        fnv1a_u64(&mut h, &v.color);
                    }
                }
            }
            RenderOp::Glass { .. } => {}
        }
    }
    h
}

struct KawarpRt {
    size: [u32; 2],
    _tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
    last_rendered_at: Option<Instant>,
    cached: Option<KawarpCacheState>,
}

struct GlassLevel {
    _tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

struct GlassPyramid {
    size: [u32; 2],
    copy_size: [u32; 2],
    copy_tex: ID3D11Texture2D,
    copy_srv: ID3D11ShaderResourceView,
    levels: [GlassLevel; GLASS_LEVELS],
    last_blur_at: Option<Instant>,
    cached_ops: Vec<GlassOpSignature>,
    cached_hashes: Vec<u64>,
}

pub(crate) fn kawarp_rt_dims(width: u32, height: u32) -> (u32, u32) {
    ((width / 4).max(1), (height / 4).max(1))
}

/// Caps half-res 8-bit UNORM Kawarp dither to 1 LSB in premultiplied output so 2x bilinear
/// upscaling eliminates 8-bit gradient banding without coarse 2x2 grain blotches.
pub(crate) fn half_res_kawarp_dither(dither: f32, alpha: f32) -> f32 {
    if !dither.is_finite() || dither <= 0.0 {
        return 0.0;
    }
    const UNORM8_LSB: f32 = 1.0 / 255.0;
    dither.min(UNORM8_LSB) / alpha.clamp(0.25, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KawarpCompositePlan {
    pub pass_w: u32,
    pub pass_h: u32,
    pub vp_x: f32,
    pub vp_y: f32,
    pub vp_w: f32,
    pub vp_h: f32,
    pub u_src: [f32; 4],
    pub u_lim: [f32; 4],
    pub u_alpha: f32,
    pub u_dither: f32,
    pub opaque: bool,
}

pub(crate) fn kawarp_is_full_window_opaque(
    req: &KawarpRequest,
    scissor: RECT,
    ppp: f32,
    screen_px: [u32; 2],
) -> bool {
    let (w, h) = (screen_px[0] as i32, screen_px[1] as i32);
    if w <= 0 || h <= 0 || !req.alpha.is_finite() || req.alpha < 0.999 || !req.rect.is_finite() {
        return false;
    }
    let ppp = ppp.max(0.1);
    scissor.left <= 0
        && scissor.top <= 0
        && scissor.right >= w
        && scissor.bottom >= h
        && (req.rect.min.x * ppp).round() <= 0.0
        && (req.rect.min.y * ppp).round() <= 0.0
        && (req.rect.max.x * ppp).round() >= screen_px[0] as f32
        && (req.rect.max.y * ppp).round() >= screen_px[1] as f32
}

pub(crate) fn compute_kawarp_composite(
    req: &KawarpRequest,
    ppp: f32,
    screen_px: [u32; 2],
) -> KawarpCompositePlan {
    let (rt_w, rt_h) = kawarp_rt_dims(screen_px[0], screen_px[1]);
    let ppp = ppp.max(0.1);
    let vp_x = (req.rect.min.x * ppp).round();
    let vp_y = (req.rect.min.y * ppp).round();
    let vp_w = ((req.rect.max.x * ppp).round() - vp_x).max(1.0);
    let vp_h = ((req.rect.max.y * ppp).round() - vp_y).max(1.0);
    let pass_w = ((vp_w as u32) / 4).clamp(1, rt_w);
    let pass_h = ((vp_h as u32) / 4).clamp(1, rt_h);
    let (rt_wf, rt_hf) = (rt_w as f32, rt_h as f32);
    let u_src = [0.0, 0.0, pass_w as f32 / rt_wf, pass_h as f32 / rt_hf];
    let (lx0, lx1) = inset_texels(0.0, pass_w as f32);
    let (ly0, ly1) = inset_texels(0.0, pass_h as f32);
    let u_lim = [lx0 / rt_wf, ly0 / rt_hf, lx1 / rt_wf, ly1 / rt_hf];
    let opaque = req.alpha.is_finite() && req.alpha >= 0.999;
    let u_alpha = if opaque {
        1.0
    } else if req.alpha.is_finite() {
        req.alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let u_dither = half_res_kawarp_dither(req.dither, u_alpha);
    KawarpCompositePlan {
        pass_w,
        pass_h,
        vp_x,
        vp_y,
        vp_w,
        vp_h,
        u_src,
        u_lim,
        u_alpha,
        u_dither,
        opaque,
    }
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
    pub sw: i32,
    pub sh: i32,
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
        let (tw, th) = pyramid_level_dims(self.sw.max(1) as u32, self.sh.max(1) as u32, i);
        let (tw, th) = (tw as i32, th as i32);
        let ax = (self.x0 >> (i + 1)).clamp(0, tw - 1);
        let ay = (self.y0 >> (i + 1)).clamp(0, th - 1);
        let cx = (self.x1 >> (i + 1)).clamp(ax + 1, tw);
        let cy = (self.y1 >> (i + 1)).clamp(ay + 1, th);
        (ax, ay, cx, cy)
    }

    pub fn tex_size(sw: i32, sh: i32, i: usize) -> (f32, f32) {
        (
            (sw >> (i + 1)).max(1) as f32,
            (sh >> (i + 1)).max(1) as f32,
        )
    }

    pub fn src_box(&self, i: usize) -> [f32; 4] {
        let (a, b, c, d) = self.level_region(i);
        let (w, h) = Self::tex_size(self.sw, self.sh, i);
        [a as f32 / w, b as f32 / h, c as f32 / w, d as f32 / h]
    }

    pub fn u_lim(&self, i: usize, contained: bool) -> [f32; 4] {
        let (w, h) = Self::tex_size(self.sw, self.sh, i);
        let (a, b, c, d) = self.level_region(i);
        let (rxl, rxh) = inset_texels(a as f32, c as f32);
        let (ryl, ryh) = inset_texels(b as f32, d as f32);
        if contained {
            let s = (2u32 << i) as f32;
            let (xl, xh) = inset_texels(
                self.vp_left.max(0) as f32 / s,
                (self.vp_left + self.vp_w).min(self.sw) as f32 / s,
            );
            let (yl, yh) = inset_texels(
                self.vp_top.max(0) as f32 / s,
                (self.vp_top + self.vp_h).min(self.sh) as f32 / s,
            );
            [
                xl.clamp(rxl, rxh) / w,
                yl.clamp(ryl, ryh) / h,
                xh.clamp(rxl, rxh) / w,
                yh.clamp(ryl, ryh) / h,
            ]
        } else {
            [rxl / w, ryl / h, rxh / w, ryh / h]
        }
    }

    /// Computes `(u_src, u_lim)` into the panel-sized `copy_tex` (`copy_size`), where
    /// `CopySubresourceRegion` wrote backbuffer `[x0..x1, y0..y1]` to destination `(0, 0)`.
    pub fn copy_tex_src_and_lim(&self, copy_size: [u32; 2], contained: bool) -> ([f32; 4], [f32; 4]) {
        let (a0, b0, c0, d0) = self.level_region(0);
        let cw_f = copy_size[0].max(1) as f32;
        let ch_f = copy_size[1].max(1) as f32;
        let ox = self.x0 as f32;
        let oy = self.y0 as f32;
        let bx0 = (a0 * 2).min(self.sw) as f32;
        let by0 = (b0 * 2).min(self.sh) as f32;
        let bx1 = (c0 * 2).min(self.sw).max((a0 * 2 + 1).min(self.sw)) as f32;
        let by1 = (d0 * 2).min(self.sh).max((b0 * 2 + 1).min(self.sh)) as f32;
        let src = [
            (bx0 - ox) / cw_f,
            (by0 - oy) / ch_f,
            (bx1 - ox) / cw_f,
            (by1 - oy) / ch_f,
        ];
        let (rxl, rxh) = inset_texels(ox, self.x1 as f32);
        let (ryl, ryh) = inset_texels(oy, self.y1 as f32);
        let lim = if contained {
            let (xl, xh) = inset_texels(
                self.vp_left.max(0) as f32,
                (self.vp_left + self.vp_w).min(self.sw) as f32,
            );
            let (yl, yh) = inset_texels(
                self.vp_top.max(0) as f32,
                (self.vp_top + self.vp_h).min(self.sh) as f32,
            );
            [
                (xl.clamp(rxl, rxh) - ox) / cw_f,
                (yl.clamp(ryl, ryh) - oy) / ch_f,
                (xh.clamp(rxl, rxh) - ox) / cw_f,
                (yh.clamp(ryl, ryh) - oy) / ch_f,
            ]
        } else {
            [
                (rxl - ox) / cw_f,
                (ryl - oy) / ch_f,
                (rxh - ox) / cw_f,
                (ryh - oy) / ch_f,
            ]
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
        sw,
        sh,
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

const EVICTION_TRIM_BYTES: usize = 4 * 1024 * 1024;
const EVICTION_TRIM_COOLDOWN: Duration = Duration::from_secs(5);

fn texture_byte_size(width: u32, height: u32, mip_levels: u32) -> usize {
    let mip0 = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if mip_levels >= 2 {
        let mip1 = ((width / 2).max(1) as usize)
            .saturating_mul((height / 2).max(1) as usize)
            .saturating_mul(4);
        mip0.saturating_add(mip1)
    } else {
        mip0
    }
}

fn should_eviction_trim(
    freed_bytes: usize,
    last_trim_at: Option<Instant>,
    now: Instant,
    scroll_active: bool,
) -> bool {
    !scroll_active
        && freed_bytes >= EVICTION_TRIM_BYTES
        && last_trim_at.is_none_or(|t| now.saturating_duration_since(t) >= EVICTION_TRIM_COOLDOWN)
}

struct D3d11Texture {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
    byte_size: usize,
    nearest: bool,
    mutable: bool,
    upload_gen: u64,
}

struct DrawCall {
    base_vertex: i32,
    index_start: u32,
    index_count: u32,
    texture_id: egui::TextureId,
    scissor: RECT,
}

enum RenderOp {
    Draw(DrawCall),
    Kawarp {
        req: KawarpRequest,
        scissor: RECT,
    },
    Glass {
        req: FrostedGlassRequest,
        plan: KawasePlan,
        scissor: RECT,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum D3d11Error {
    #[error("Win32/D3D11 error: {0}")]
    Win32(#[from] windows::core::Error),
    #[error("D3D11 device lost ({0:?})")]
    DeviceLost(windows::core::HRESULT),
    #[error("Window size must be positive")]
    EmptySwapChain,
}

impl D3d11Error {
    #[inline]
    pub fn is_device_lost(&self) -> bool {
        matches!(self, Self::DeviceLost(_))
    }
}

fn is_device_lost_hr(hr: windows::core::HRESULT) -> bool {
    hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET
}

fn classify_d3d11_error(device: &ID3D11Device, err: windows::core::Error) -> D3d11Error {
    let code = err.code();
    if is_device_lost_hr(code) {
        return D3d11Error::DeviceLost(code);
    }
    // SAFETY: `device` is a live COM object; `GetDeviceRemovedReason` is read-only.
    if let Err(removed) = unsafe { device.GetDeviceRemovedReason() } {
        return D3d11Error::DeviceLost(removed.code());
    }
    D3d11Error::Win32(err)
}

fn classify_err(device: &ID3D11Device, err: D3d11Error) -> D3d11Error {
    match err {
        D3d11Error::Win32(w) => classify_d3d11_error(device, w),
        other => other,
    }
}

pub struct D3d11Renderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    back_buffer: Option<ID3D11Texture2D>,
    rtv: Option<ID3D11RenderTargetView>,
    width: u32,
    height: u32,
    hidden: bool,
    swapchain_shrunk: bool,
    swapchain_needs_resize: bool,
    scroll_active: bool,
    last_frame_had_kawarp: bool,
    last_screen_size_pts: Option<[f32; 2]>,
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
    kawarp_vs: Option<ID3D11VertexShader>,
    kawarp_ps: Option<ID3D11PixelShader>,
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
    kawarp_rt: Option<KawarpRt>,

    vertex_buffer: Option<ID3D11Buffer>,
    vertex_capacity: usize,
    index_buffer: Option<ID3D11Buffer>,
    index_capacity: usize,

    textures: HashMap<egui::TextureId, D3d11Texture>,
    mutable_texture_ids: HashSet<egui::TextureId>,
    texture_upload_gen: u64,
    freed_bytes_since_trim: usize,
    last_trim_at: Option<Instant>,
    scratch_vertices: Vec<GpuVertex>,
    scratch_indices: Vec<u32>,
    scratch_ops: Vec<RenderOp>,
    scratch_rgba: Vec<u8>,
    gpu_profiler: Option<GpuProfiler>,
}

impl D3d11Renderer {
    pub fn new(hwnd_raw: isize, width: u32, height: u32) -> Result<Self, D3d11Error> {
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let init_w = width.max(1);
        let init_h = height.max(1);

        // SAFETY: Win32 DXGI/D3D11 calls are invoked with valid descriptors and non-null pointers.
        unsafe {
            let factory2: IDXGIFactory2 = CreateDXGIFactory1()?;

            // Hard-lock integrated GPU 0 (`DXGI_GPU_PREFERENCE_MINIMUM_POWER`) so hybrid laptops never wake discrete GPU 1.
            let adapter: IDXGIAdapter1 = match factory2.cast::<IDXGIFactory6>() {
                Ok(factory6) => {
                    factory6.EnumAdapterByGpuPreference(0, D3D11_GPU_PREFERENCE)?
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
            // Cap DXGI queued frames to 1 so clicks/hover never lag 2-3 frames behind iGPU backpressure.
            if let Ok(dxgi_dev1) = device.cast::<IDXGIDevice1>() {
                let _ = dxgi_dev1.SetMaximumFrameLatency(1);
            }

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
                BufferCount: SWAPCHAIN_BUFFER_COUNT,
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

            let load_ps = |dxbc: &[u8]| -> Result<ID3D11PixelShader, D3d11Error> {
                let mut shader: Option<ID3D11PixelShader> = None;
                device.CreatePixelShader(dxbc, None, Some(&mut shader))?;
                shader.ok_or(D3d11Error::EmptySwapChain)
            };
            let glass_blit_ps = load_ps(GLASS_BLIT_PS_DXBC)?;
            let glass_down_ps = load_ps(GLASS_DOWN_PS_DXBC)?;
            let glass_up_ps = load_ps(GLASS_UP_PS_DXBC)?;
            let glass_show_ps = load_ps(GLASS_SHOW_PS_DXBC)?;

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

            let gpu_profiler = if gpu_profile_enabled() {
                GpuProfiler::new(&device).ok()
            } else {
                None
            };

            Ok(Self {
                device,
                context,
                swap_chain,
                back_buffer: Some(back_buffer),
                rtv: Some(rtv),
                width: init_w,
                height: init_h,
                hidden: false,
                swapchain_shrunk: false,
                swapchain_needs_resize: false,
                scroll_active: false,
                last_frame_had_kawarp: false,
                last_screen_size_pts: None,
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
                kawarp_vs: None,
                kawarp_ps: None,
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
                kawarp_rt: None,
                vertex_buffer: None,
                vertex_capacity: 0,
                index_buffer: None,
                index_capacity: 0,
                textures: HashMap::new(),
                mutable_texture_ids: HashSet::new(),
                texture_upload_gen: 1,
                freed_bytes_since_trim: 0,
                last_trim_at: None,
                scratch_vertices: Vec::with_capacity(4096),
                scratch_indices: Vec::with_capacity(8192),
                scratch_ops: Vec::with_capacity(128),
                scratch_rgba: Vec::new(),
                gpu_profiler,
            })
        }
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn adapter_ids(&self) -> (u32, u32) {
        (self.adapter_vendor_id, self.adapter_device_id)
    }

    /// Returns whether the most recently rendered frame contained any `RenderOp::Kawarp` backdrop pass.
    pub fn last_frame_had_kawarp(&self) -> bool {
        self.last_frame_had_kawarp
    }

    /// Sets the active `FramePacer` mode label reported by the opt-in `BONG_GPU_PROFILE=1` summary.
    pub fn set_profile_pace_mode(&mut self, mode: &'static str) {
        if let Some(ref mut profiler) = self.gpu_profiler {
            profiler.pace_mode = mode;
        }
    }

    /// Marks whether `PaceMode::Scroll` is active so Dual Kawase glass blur can refresh at ~24 FPS
    /// (`>= 42 ms`) while egui 2D scrolling renders at full native 144 Hz.
    pub fn set_scroll_active(&mut self, active: bool) {
        self.scroll_active = active;
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Halts all D3D11 draw/blur passes and swapchain `Present()` while occluded or minimized,
    /// releasing transient RTs and shrinking swapchain buffers to 1x1 before `ClearState(); Flush(); Trim()`.
    pub fn set_hidden(&mut self, hidden: bool) {
        if self.hidden == hidden {
            return;
        }
        self.hidden = hidden;
        if hidden {
            self.scroll_active = false;
            self.last_frame_had_kawarp = false;
            self.last_screen_size_pts = None;
            self.glass_pyramid = None;
            self.kawarp_rt = None;
            self.rtv = None;
            self.back_buffer = None;
            self.vertex_buffer = None;
            self.vertex_capacity = 0;
            self.index_buffer = None;
            self.index_capacity = 0;
            self.scratch_vertices.clear();
            self.scratch_vertices.shrink_to_fit();
            self.scratch_indices.clear();
            self.scratch_indices.shrink_to_fit();
            self.scratch_ops.clear();
            self.scratch_ops.shrink_to_fit();
            self.scratch_rgba.clear();
            self.scratch_rgba.shrink_to_fit();
            if let Some(ref mut profiler) = self.gpu_profiler {
                profiler.reset();
            }
            // SAFETY: Single-threaded D3D11 context clears all pipeline bindings and flushes
            // deferred destruction before shrinking the swapchain to 1x1 and calling `IDXGIDevice3::Trim()`.
            unsafe {
                self.context.ClearState();
                self.context.Flush();
                match self.swap_chain.ResizeBuffers(
                    SWAPCHAIN_BUFFER_COUNT,
                    1,
                    1,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                ) {
                    Ok(()) => {
                        self.swapchain_shrunk = true;
                    }
                    Err(err) => {
                        tracing::warn!("D3D11 hidden 1x1 ResizeBuffers failed: {err}");
                    }
                }
                self.context.ClearState();
                self.context.Flush();
            }
            self.trim();
            self.freed_bytes_since_trim = 0;
            self.last_trim_at = Some(Instant::now());
        } else if (self.swapchain_shrunk
            || self.swapchain_needs_resize
            || self.rtv.is_none()
            || self.back_buffer.is_none())
            && self.width > 0
            && self.height > 0
        {
            if let Err(err) = self.resize(self.width, self.height) {
                tracing::warn!("D3D11 restore ResizeBuffers failed: {err}");
            }
        }
    }

    /// Flushes deferred D3D11 destruction before releasing DXGI/driver scratch memory.
    pub fn flush_and_trim(&mut self) {
        // SAFETY: Single-threaded immediate context flush before DXGI trim.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
        self.trim();
        self.freed_bytes_since_trim = 0;
        self.last_trim_at = Some(Instant::now());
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
        self.last_screen_size_pts = None;
        if let Some(ref mut profiler) = self.gpu_profiler {
            profiler.reset();
        }
        if width == 0 || height == 0 {
            // SAFETY: Unbind SRVs before releasing transient offscreen targets on zero-sized/minimized resize.
            unsafe {
                self.context.PSSetShaderResources(0, Some(&[None, None]));
            }
            self.glass_pyramid = None;
            self.kawarp_rt = None;
            return Ok(());
        }

        // SAFETY: SRV, RTV, and back_buffer are all unbound and dropped before SwapChain ResizeBuffers.
        // Mark `swapchain_needs_resize` before attempting `ResizeBuffers` so any transient failure
        // forces `render()` to retry `resize()` rather than binding a stale-sized backbuffer.
        self.swapchain_needs_resize = true;
        unsafe {
            self.context.PSSetShaderResources(0, Some(&[None, None]));
            self.context.OMSetRenderTargets(None, None);
            self.rtv = None;
            self.back_buffer = None;
            self.glass_pyramid = None;
            self.kawarp_rt = None;
            self.context.Flush();
            self.swap_chain
                .ResizeBuffers(
                    SWAPCHAIN_BUFFER_COUNT,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .map_err(|e| classify_d3d11_error(&self.device, e))?;
            let (bb, rtv) = create_rtv(&self.device, &self.swap_chain)
                .map_err(|e| classify_err(&self.device, e))?;
            self.back_buffer = Some(bb);
            self.rtv = Some(rtv);
            self.swapchain_shrunk = false;
            self.swapchain_needs_resize = false;
        }
        Ok(())
    }

    fn free_textures(&mut self, ids: &[egui::TextureId]) {
        if ids.is_empty() {
            return;
        }
        // SAFETY: Unbind pixel shader SRV slots before dropping textures so UMA drivers
        // release bound SRV references promptly instead of pinning evicted heaps.
        unsafe {
            self.context.PSSetShaderResources(0, Some(&[None, None]));
        }
        for id in ids {
            if let Some(tex) = self.textures.remove(id) {
                self.freed_bytes_since_trim =
                    self.freed_bytes_since_trim.saturating_add(tex.byte_size);
            }
            self.mutable_texture_ids.remove(id);
        }
        let now = Instant::now();
        if should_eviction_trim(
            self.freed_bytes_since_trim,
            self.last_trim_at,
            now,
            self.scroll_active,
        ) {
            // SAFETY: Single-threaded immediate context flush + DXGI trim off the scroll path.
            unsafe {
                self.context.Flush();
            }
            self.trim();
            self.freed_bytes_since_trim = 0;
            self.last_trim_at = Some(now);
        }
    }

    pub fn apply_textures_delta(
        &mut self,
        textures_delta: &egui::TexturesDelta,
    ) -> Result<(), D3d11Error> {
        let upload_res: Result<(), D3d11Error> = (|| {
            if !textures_delta.set.is_empty() {
                for (id, delta) in &textures_delta.set {
                    self.upload_texture(*id, delta)
                        .map_err(|e| classify_err(&self.device, e))?;
                }
                self.scratch_rgba.clear();
                self.scratch_rgba.shrink_to(64 * 1024);
            }
            Ok(())
        })();
        self.free_textures(&textures_delta.free);
        upload_res
    }

    pub fn render(
        &mut self,
        clear_rgba: [f32; 4],
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures_delta: &egui::TexturesDelta,
    ) -> Result<(), D3d11Error> {
        let res = self.render_inner(clear_rgba, pixels_per_point, primitives, textures_delta);
        self.free_textures(&textures_delta.free);
        res
    }

    fn render_inner(
        &mut self,
        clear_rgba: [f32; 4],
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures_delta: &egui::TexturesDelta,
    ) -> Result<(), D3d11Error> {
        if self.hidden {
            return Ok(());
        }
        let prof_cpu_start = if self.gpu_profiler.is_some() {
            Some(Instant::now())
        } else {
            None
        };
        let tex_uploads = textures_delta.set.len() as u64;
        if !textures_delta.set.is_empty() {
            for (id, delta) in &textures_delta.set {
                self.upload_texture(*id, delta)
                    .map_err(|e| classify_err(&self.device, e))?;
            }
            self.scratch_rgba.clear();
            self.scratch_rgba.shrink_to(64 * 1024);
        }

        if self.width == 0 || self.height == 0 {
            self.last_frame_had_kawarp = false;
            return Ok(());
        }

        if self.swapchain_shrunk || self.swapchain_needs_resize {
            self.resize(self.width, self.height)?;
        }
        if self.rtv.is_none() || self.back_buffer.is_none() {
            // SAFETY: Device and swap chain are live; recreates RTV if previously cleared.
            unsafe {
                let (bb, rtv) = create_rtv(&self.device, &self.swap_chain)
                    .map_err(|e| classify_err(&self.device, e))?;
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
                            });
                        }
                    }
                }
            }
        }

        self.last_frame_had_kawarp = self
            .scratch_ops
            .iter()
            .any(|op| matches!(op, RenderOp::Kawarp { .. }));

        // Skip full-screen ClearRenderTargetView when op 0 is an opaque full-window Kawarp pass
        // (`alpha >= 0.999`) with live textures that overwrites every pixel of `back_buffer` with `opaque_blend_state`.
        let skips_clear = matches!(
            self.scratch_ops.first(),
            Some(RenderOp::Kawarp { req, scissor })
                if kawarp_is_full_window_opaque(req, *scissor, ppp, [self.width, self.height])
                    && self.textures.contains_key(&req.tex_a)
                    && self.textures.contains_key(&req.tex_b)
        );

        let now_frame = Instant::now();
        let mut glass_sigs = Vec::new();
        let mut glass_plans = Vec::new();
        let mut glass_hashes = Vec::new();
        let screen_size = [self.width, self.height];
        for (op_idx, op) in self.scratch_ops.iter().enumerate() {
            if let RenderOp::Glass { req, plan, .. } = op {
                let sig = GlassOpSignature::from_plan(plan, req.contained);
                let hash = compute_glass_backdrop_hash(
                    clear_rgba,
                    screen_size,
                    ppp,
                    sig,
                    *plan,
                    &self.scratch_ops[..op_idx],
                    &self.scratch_vertices,
                    &self.scratch_indices,
                    |tid| self.textures.get(&tid).map_or(0, |t| t.upload_gen),
                );
                glass_sigs.push(sig);
                glass_plans.push(*plan);
                glass_hashes.push(hash);
            }
        }
        let glass_overlap = glass_ops_have_level0_overlap(&glass_plans);
        let (has_valid_glass_cache, ops_match_glass_cache, last_blur_at) =
            if let Some(ref pyr) = self.glass_pyramid {
                let valid = pyr.size == [self.width, self.height]
                    && pyr.last_blur_at.is_some()
                    && pyr.cached_hashes.len() == glass_hashes.len();
                let same_ops = pyr.cached_ops == glass_sigs;
                (valid, same_ops, pyr.last_blur_at)
            } else {
                (false, false, None)
            };
        let glass_refresh_flags: Vec<bool> = glass_hashes
            .iter()
            .enumerate()
            .map(|(i, &hash)| {
                let backdrop_matches = self
                    .glass_pyramid
                    .as_ref()
                    .and_then(|pyr| pyr.cached_hashes.get(i).copied())
                    .is_some_and(|prev| prev == hash);
                glass_blur_needs_refresh(
                    self.scroll_active,
                    has_valid_glass_cache,
                    ops_match_glass_cache,
                    backdrop_matches,
                    glass_overlap,
                    last_blur_at,
                    now_frame,
                )
            })
            .collect();
        let any_glass_refreshed = glass_refresh_flags.iter().any(|&f| f);

        let mut prof_draw_calls = 0u64;
        let mut prof_kawarp_full = 0u64;
        let mut prof_kawarp_blit = 0u64;
        let mut prof_glass_ops = 0u64;
        let mut prof_glass_kpx = 0.0f64;

        // SAFETY: All D3D11 resources belong to `self.device` on this single UI thread.
        unsafe {
            let active_slot = if let Some(ref mut profiler) = self.gpu_profiler {
                profiler.begin_frame(&self.context)
            } else {
                None
            };

            let render_res: Result<(), D3d11Error> = (|| {
                let full_viewport = D3D11_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: self.width as f32,
                    Height: self.height as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                };
                if !skips_clear {
                    let rtv_slice = [Some(bb_rtv.clone())];
                    self.context.OMSetRenderTargets(Some(&rtv_slice), None);
                    self.context.ClearRenderTargetView(&bb_rtv, &clear_rgba);
                    self.context.RSSetViewports(Some(&[full_viewport]));
                }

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

                        let screen_size_pts = [self.width as f32 / ppp, self.height as f32 / ppp];
                        if self.last_screen_size_pts != Some(screen_size_pts) {
                            let mut mapped_cb = D3D11_MAPPED_SUBRESOURCE::default();
                            self.context.Map(
                                &self.constant_buffer,
                                0,
                                D3D11_MAP_WRITE_DISCARD,
                                0,
                                Some(&mut mapped_cb),
                            )?;
                            let constants = ScreenConstants {
                                screen_size: screen_size_pts,
                                _pad: [0.0, 0.0],
                            };
                            copy_nonoverlapping(
                                &constants,
                                mapped_cb.pData.cast::<ScreenConstants>(),
                                1,
                            );
                            self.context.Unmap(&self.constant_buffer, 0);
                            self.last_screen_size_pts = Some(screen_size_pts);
                        }
                    }

                    let mut egui_bound = false;
                    let mut last_scissor: Option<RECT> = None;
                    let mut last_tex_id: Option<egui::TextureId> = None;
                    let mut last_nearest: Option<bool> = None;
                    let mut glass_op_cursor = 0usize;

                    for idx in 0..self.scratch_ops.len() {
                        match self.scratch_ops[idx] {
                            RenderOp::Draw(ref draw) => {
                                let Some(tex) = self.textures.get(&draw.texture_id) else {
                                    continue;
                                };
                                if !egui_bound {
                                    self.bind_egui_pipeline(&bb_rtv, &full_viewport);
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
                                self.context.DrawIndexed(
                                    draw.index_count,
                                    draw.index_start,
                                    draw.base_vertex,
                                );
                                prof_draw_calls += 1;
                            }
                            RenderOp::Kawarp { req, scissor } => {
                                let span_idx = active_slot.and_then(|s_idx| {
                                    let slot =
                                        &mut self.gpu_profiler.as_mut()?.slots[s_idx];
                                    if slot.kawarp_span_count < GPU_PROF_MAX_SPANS {
                                        let sp = slot.kawarp_span_count;
                                        self.context.End(&slot.kawarp_spans[sp].0);
                                        Some(sp)
                                    } else {
                                        None
                                    }
                                });
                                let kawarp_res = self.render_kawarp(
                                    &bb_rtv,
                                    req,
                                    scissor,
                                    ppp,
                                )?;
                                if let (Some(s_idx), Some(sp)) = (active_slot, span_idx) {
                                    if let Some(ref mut profiler) = self.gpu_profiler {
                                        let slot = &mut profiler.slots[s_idx];
                                        self.context.End(&slot.kawarp_spans[sp].1);
                                        slot.kawarp_span_count = sp + 1;
                                    }
                                }
                                match kawarp_res {
                                    Some(true) => prof_kawarp_full += 1,
                                    Some(false) => prof_kawarp_blit += 1,
                                    None => {}
                                }
                                egui_bound = false;
                                last_scissor = None;
                                last_tex_id = None;
                                last_nearest = None;
                            }
                            RenderOp::Glass { req, plan, scissor } => {
                                let span_idx = active_slot.and_then(|s_idx| {
                                    let slot =
                                        &mut self.gpu_profiler.as_mut()?.slots[s_idx];
                                    if slot.glass_span_count < GPU_PROF_MAX_SPANS {
                                        let sp = slot.glass_span_count;
                                        self.context.End(&slot.glass_spans[sp].0);
                                        Some(sp)
                                    } else {
                                        None
                                    }
                                });
                                let refresh_this_glass = glass_refresh_flags
                                    .get(glass_op_cursor)
                                    .copied()
                                    .unwrap_or(true);
                                glass_op_cursor += 1;
                                self.render_frosted_glass(
                                    &back_buffer,
                                    &bb_rtv,
                                    req,
                                    plan,
                                    scissor,
                                    ppp,
                                    KawaseEdges {
                                        contained: req.contained,
                                        fade: req.fade,
                                        feather: req.feather,
                                        bright: 1.0,
                                    },
                                    refresh_this_glass,
                                )?;
                                if let (Some(s_idx), Some(sp)) = (active_slot, span_idx) {
                                    if let Some(ref mut profiler) = self.gpu_profiler {
                                        let slot = &mut profiler.slots[s_idx];
                                        self.context.End(&slot.glass_spans[sp].1);
                                        slot.glass_span_count = sp + 1;
                                    }
                                }
                                prof_glass_ops += 1;
                                if prof_cpu_start.is_some() {
                                    let vis_w = ((plan.vp_left + plan.vp_w)
                                        .min(scissor.right)
                                        .min(plan.sw)
                                        - plan.vp_left.max(scissor.left).max(0))
                                        .max(0) as f64;
                                    let vis_h = ((plan.vp_top + plan.vp_h)
                                        .min(scissor.bottom)
                                        .min(plan.sh)
                                        - plan.vp_top.max(scissor.top).max(0))
                                        .max(0) as f64;
                                    prof_glass_kpx += (vis_w * vis_h) / 1000.0;
                                }
                                egui_bound = false;
                                last_scissor = None;
                                last_tex_id = None;
                                last_nearest = None;
                            }
                        }
                    }
                }
                Ok(())
            })();

            if let (Some(s_idx), Some(ref mut profiler)) = (active_slot, self.gpu_profiler.as_mut())
            {
                profiler.end_frame(&self.context, s_idx, render_res.is_ok());
            }
            render_res.map_err(|e| classify_err(&self.device, e))?;

            let present_start = prof_cpu_start.map(|_| Instant::now());
            let present_hr = self.swap_chain.Present(1, DXGI_PRESENT(0));
            let present_end = prof_cpu_start.map(|_| Instant::now());
            if is_device_lost_hr(present_hr) {
                return Err(D3d11Error::DeviceLost(present_hr));
            }
            if present_hr.is_err() && present_hr != DXGI_STATUS_OCCLUDED {
                return Err(classify_d3d11_error(&self.device, present_hr.into()));
            }

            if let (Some(cpu_start), Some(p_start), Some(p_end), Some(ref mut profiler)) = (
                prof_cpu_start,
                present_start,
                present_end,
                self.gpu_profiler.as_mut(),
            ) {
                let cpu_render_ms = p_start.saturating_duration_since(cpu_start).as_secs_f64()
                    * 1000.0;
                let present_ms = p_end.saturating_duration_since(p_start).as_secs_f64() * 1000.0;
                profiler.record_frame_and_maybe_report(FrameCounters {
                    draw_calls: prof_draw_calls,
                    vertices: self.scratch_vertices.len() as u64,
                    tex_uploads,
                    kawarp_full: prof_kawarp_full,
                    kawarp_blit: prof_kawarp_blit,
                    glass_ops: prof_glass_ops,
                    glass_kpx: prof_glass_kpx,
                    cpu_render_ms,
                    present_ms,
                });
            }
        }

        if !glass_sigs.is_empty() {
            if let Some(ref mut pyr) = self.glass_pyramid {
                if glass_overlap {
                    pyr.last_blur_at = None;
                    pyr.cached_ops.clear();
                    pyr.cached_hashes.clear();
                } else if any_glass_refreshed {
                    pyr.last_blur_at = Some(now_frame);
                    if pyr.cached_ops != glass_sigs || pyr.cached_hashes.len() != glass_hashes.len() {
                        pyr.cached_ops = glass_sigs;
                        pyr.cached_hashes = glass_hashes;
                    } else {
                        for (i, &refreshed) in glass_refresh_flags.iter().enumerate() {
                            if refreshed {
                                pyr.cached_hashes[i] = glass_hashes[i];
                            }
                        }
                    }
                }
            }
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

    fn ensure_glass_pyramid(
        &mut self,
        min_copy_w: u32,
        min_copy_h: u32,
    ) -> Result<(), D3d11Error> {
        let target_size = [self.width, self.height];
        let req_w = min_copy_w.clamp(1, self.width.max(1));
        let req_h = min_copy_h.clamp(1, self.height.max(1));
        if let Some(ref mut pyr) = self.glass_pyramid {
            if pyr.size == target_size {
                if pyr.copy_size[0] >= req_w && pyr.copy_size[1] >= req_h {
                    return Ok(());
                }
                let new_cw = pyr.copy_size[0].max(req_w).min(self.width.max(1));
                let new_ch = pyr.copy_size[1].max(req_h).min(self.height.max(1));
                // SAFETY: Unbinds PS SRV before growing the panel-sized copy texture lazily.
                unsafe {
                    self.context.PSSetShaderResources(0, Some(&[None]));
                    let (copy_tex, _, copy_srv) =
                        create_glass_tex(&self.device, new_cw, new_ch, false)?;
                    pyr.copy_tex = copy_tex;
                    pyr.copy_srv = copy_srv;
                    pyr.copy_size = [new_cw, new_ch];
                }
                return Ok(());
            }
        }
        // SAFETY: Allocates panel-sized copy SRV texture + 3-level half..1/8 R8G8B8A8_UNORM pyramid on `self.device`.
        unsafe {
            let (copy_tex, _, copy_srv) = create_glass_tex(&self.device, req_w, req_h, false)?;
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
                copy_size: [req_w, req_h],
                copy_tex,
                copy_srv,
                levels,
                last_blur_at: None,
                cached_ops: Vec::new(),
                cached_hashes: Vec::new(),
            });
        }
        Ok(())
    }

    fn ensure_kawarp_shaders(&mut self) -> Result<(), D3d11Error> {
        if self.kawarp_vs.is_some() && self.kawarp_ps.is_some() {
            return Ok(());
        }
        let mem_before = bong::audio::read_process_memory_mb();
        // SAFETY: `self.device` is live and Kawarp DXBC blobs are compile-time verified.
        unsafe {
            if self.kawarp_vs.is_none() {
                let mut vs: Option<ID3D11VertexShader> = None;
                self.device
                    .CreateVertexShader(KAWARP_VS_DXBC, None, Some(&mut vs))?;
                self.kawarp_vs = Some(vs.ok_or(D3d11Error::EmptySwapChain)?);
            }
            if self.kawarp_ps.is_none() {
                let mut ps: Option<ID3D11PixelShader> = None;
                self.device
                    .CreatePixelShader(KAWARP_PS_DXBC, None, Some(&mut ps))?;
                self.kawarp_ps = Some(ps.ok_or(D3d11Error::EmptySwapChain)?);
            }
        }
        let mem_after = bong::audio::read_process_memory_mb();
        tracing::info!(
            "[RAM Checkpoint Kawarp] After ensure_kawarp_shaders(): PrivateWS={:.1} MB (delta={:+.1} MB), WS={:.1} MB (delta={:+.1} MB), Commit={:.1} MB (delta={:+.1} MB)",
            mem_after.private_working_set_mb,
            mem_after.private_working_set_mb - mem_before.private_working_set_mb,
            mem_after.working_set_mb,
            mem_after.working_set_mb - mem_before.working_set_mb,
            mem_after.private_commit_mb,
            mem_after.private_commit_mb - mem_before.private_commit_mb,
        );
        Ok(())
    }

    fn ensure_kawarp_rt(&mut self) -> Result<(), D3d11Error> {
        let (kw, kh) = kawarp_rt_dims(self.width, self.height);
        let target_size = [kw, kh];
        if self
            .kawarp_rt
            .as_ref()
            .is_some_and(|rt| rt.size == target_size)
        {
            return Ok(());
        }
        // SAFETY: Allocates reusable quarter-res R8G8B8A8_UNORM offscreen render target + SRV on `self.device`.
        unsafe {
            let (tex, rtv, srv) = create_glass_tex(&self.device, kw, kh, true)?;
            self.kawarp_rt = Some(KawarpRt {
                size: target_size,
                _tex: tex,
                rtv: rtv.ok_or(D3d11Error::EmptySwapChain)?,
                srv,
                last_rendered_at: None,
                cached: None,
            });
        }
        Ok(())
    }

    unsafe fn render_kawarp(
        &mut self,
        main_rtv: &ID3D11RenderTargetView,
        req: KawarpRequest,
        scissor: RECT,
        ppp: f32,
    ) -> Result<Option<bool>, D3d11Error> {
        if !req.rect.is_finite() {
            return Ok(None);
        }
        let (Some(tex_a), Some(tex_b)) =
            (self.textures.get(&req.tex_a), self.textures.get(&req.tex_b))
        else {
            return Ok(None);
        };
        let (srv_a, srv_b) = (tex_a.srv.clone(), tex_b.srv.clone());

        let plan = compute_kawarp_composite(&req, ppp, [self.width, self.height]);
        if plan.u_alpha <= 0.0 {
            return Ok(None);
        }

        self.ensure_kawarp_rt()?;
        let now = Instant::now();
        let next_cache = KawarpCacheState {
            tex_a: req.tex_a,
            tex_b: req.tex_b,
            pass_w: plan.pass_w,
            pass_h: plan.pass_h,
            blend: req.blend,
            intensity: req.intensity,
            saturation: req.saturation,
            dim: req.dim,
            contrast: req.contrast,
            rotate: req.rotate,
            alpha: plan.u_alpha,
            time: req.time,
            scale: req.scale,
        };
        let (needs_redraw, krt_rtv, krt_srv) = {
            let Some(ref krt) = self.kawarp_rt else {
                return Ok(None);
            };
            (
                kawarp_needs_redraw(
                    krt.last_rendered_at,
                    krt.cached.as_ref(),
                    &next_cache,
                    now,
                ),
                krt.rtv.clone(),
                krt.srv.clone(),
            )
        };

        let dst_vp = D3D11_VIEWPORT {
            TopLeftX: plan.vp_x,
            TopLeftY: plan.vp_y,
            Width: plan.vp_w,
            Height: plan.vp_h,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let pass = GlassPassConstants {
            u_src: plan.u_src,
            u_lim: plan.u_lim,
            u_step: [0.0, 0.0],
            _pad: [0.0, 0.0],
        };

        unsafe {
            // Shared IA + sampler setup so cache-hit step 2 stays self-contained after egui draws.
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context
                .PSSetSamplers(0, Some(&[Some(self.linear_sampler.clone())]));

            if needs_redraw {
                self.ensure_kawarp_shaders()?;
                let (Some(kawarp_vs), Some(kawarp_ps)) =
                    (self.kawarp_vs.as_ref(), self.kawarp_ps.as_ref())
                else {
                    return Ok(None);
                };
                // 1. Render 64x64 procedural Kawarp grid into cached quarter-res offscreen RT (<=24 FPS).
                let quarter_vp = D3D11_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: plan.pass_w as f32,
                    Height: plan.pass_h as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                };
                let cb = KawarpConstants {
                    u_blend: req.blend,
                    u_time: req.time,
                    u_intensity: req.intensity,
                    u_scale: req.scale,
                    u_saturation: req.saturation,
                    u_dim: req.dim,
                    u_resolution: [plan.pass_w as f32, plan.pass_h as f32],
                    u_contrast: req.contrast,
                    u_dither: plan.u_dither,
                    u_rotate: req.rotate,
                    u_alpha: plan.u_alpha,
                };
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

                self.context
                    .PSSetShaderResources(0, Some(&[Some(srv_a), Some(srv_b)]));
                let quarter_rtv = [Some(krt_rtv)];
                self.context.OMSetRenderTargets(Some(&quarter_rtv), None);
                self.context.RSSetViewports(Some(&[quarter_vp]));
                self.context.RSSetState(&self.no_scissor_rast);
                self.context
                    .OMSetBlendState(&self.opaque_blend_state, None, u32::MAX);
                self.context.VSSetShader(kawarp_vs, None);
                let kawarp_cb_opt = [Some(self.kawarp_cb.clone())];
                self.context.VSSetConstantBuffers(0, Some(&kawarp_cb_opt));
                self.context.PSSetShader(kawarp_ps, None);
                self.context.PSSetConstantBuffers(0, Some(&kawarp_cb_opt));
                self.context.Draw(KAWARP_VERTEX_COUNT, 0);

                if let Some(ref mut krt) = self.kawarp_rt {
                    krt.last_rendered_at = Some(now);
                    krt.cached = Some(next_cache);
                }
            }

            // 2. Composite quarter-res Kawarp RT onto `back_buffer` via 1 fullscreen triangle with `linear_sampler`.
            let composite_blend = if plan.opaque {
                &self.opaque_blend_state
            } else {
                &self.blend_state
            };
            let mut mapped_pass = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.pass_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped_pass),
            )?;
            copy_nonoverlapping(&pass, mapped_pass.pData.cast::<GlassPassConstants>(), 1);
            self.context.Unmap(&self.pass_cb, 0);

            let main_rtv_slice = [Some(main_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&main_rtv_slice), None);
            self.context.RSSetViewports(Some(&[dst_vp]));
            self.context.RSSetState(&self.rasterizer_state);
            self.context.RSSetScissorRects(Some(&[scissor]));
            self.context
                .OMSetBlendState(composite_blend, None, u32::MAX);
            self.context.VSSetShader(&self.glass_vs, None);
            self.context.PSSetShader(&self.glass_blit_ps, None);
            let pass_cb_opt = [Some(self.pass_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&pass_cb_opt));
            self.context
                .PSSetShaderResources(0, Some(&[Some(krt_srv), None]));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(Some(needs_redraw))
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn run_glass_pass(
        &self,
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
            let srv_opt = [Some(src_srv.clone())];
            self.context.PSSetShaderResources(0, Some(&srv_opt));
            self.context.Draw(3, 0);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render_frosted_glass(
        &mut self,
        back_buffer: &ID3D11Texture2D,
        main_rtv: &ID3D11RenderTargetView,
        req: FrostedGlassRequest,
        plan: KawasePlan,
        scissor: RECT,
        ppp: f32,
        edges: KawaseEdges,
        refresh_blur: bool,
    ) -> Result<(), D3d11Error> {
        let copy_w = (plan.x1 - plan.x0).max(1) as u32;
        let copy_h = (plan.y1 - plan.y0).max(1) as u32;
        self.ensure_glass_pyramid(copy_w, copy_h)?;
        let Some(ref pyr) = self.glass_pyramid else {
            return Ok(());
        };
        let copy_size = pyr.copy_size;

        let sw = self.width as i32;
        let sh = self.height as i32;

        unsafe {
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.glass_vs, None);
            self.context
                .PSSetSamplers(0, Some(&[Some(self.linear_sampler.clone())]));
            let pass_cb_opt = [Some(self.pass_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&pass_cb_opt));

            if refresh_blur {
                // Unbind swapchain `back_buffer` RTV before copying only the snapped, padded panel sub-rect to (0, 0).
                self.context.PSSetShaderResources(0, Some(&[None]));
                self.context.OMSetRenderTargets(None, None);
                let copy_box = D3D11_BOX {
                    left: plan.x0 as u32,
                    top: plan.y0 as u32,
                    front: 0,
                    right: plan.x1 as u32,
                    bottom: plan.y1 as u32,
                    back: 1,
                };
                self.context.CopySubresourceRegion(
                    &pyr.copy_tex,
                    0,
                    0,
                    0,
                    0,
                    back_buffer,
                    0,
                    Some(&copy_box),
                );

                self.context
                    .OMSetBlendState(&self.opaque_blend_state, None, u32::MAX);
                self.context.RSSetState(&self.no_scissor_rast);

                let (a0, b0, c0, d0) = plan.level_region(0);
                let (u_src, u_lim) = plan.copy_tex_src_and_lim(copy_size, edges.contained);
                self.context.PSSetShader(&self.glass_blit_ps, None);
                self.run_glass_pass(
                    &pyr.copy_srv,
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
                if plan.n > 1 {
                    self.context.PSSetShader(&self.glass_down_ps, None);
                    for i in 1..plan.n {
                        let (a, b, c, d) = plan.level_region(i);
                        let (w, h) = KawasePlan::tex_size(sw, sh, i - 1);
                        self.run_glass_pass(
                            &pyr.levels[i - 1].srv,
                            &pyr.levels[i].rtv,
                            a,
                            b,
                            c - a,
                            d - b,
                            &GlassPassConstants {
                                u_src: plan.src_box(i - 1),
                                u_lim: plan.u_lim(i - 1, edges.contained),
                                u_step: [plan.offset / w, plan.offset / h],
                                _pad: [0.0, 0.0],
                            },
                        )?;
                    }

                    // 3. GLASS_UP for i in (0..n-1).rev(): 8-tap Dual Kawase tent / 12.
                    self.context.PSSetShader(&self.glass_up_ps, None);
                    for i in (0..plan.n - 1).rev() {
                        let (a, b, c, d) = plan.level_region(i);
                        let (w, h) = KawasePlan::tex_size(sw, sh, i + 1);
                        self.run_glass_pass(
                            &pyr.levels[i + 1].srv,
                            &pyr.levels[i].rtv,
                            a,
                            b,
                            c - a,
                            d - b,
                            &GlassPassConstants {
                                u_src: plan.src_box(i + 1),
                                u_lim: plan.u_lim(i + 1, edges.contained),
                                u_step: [plan.offset * 0.5 / w, plan.offset * 0.5 / h],
                                _pad: [0.0, 0.0],
                            },
                        )?;
                    }
                }
            }

            // 4. GLASS_SHOW onto backbuffer within panel viewport & scissor.
            let (w0, h0) = KawasePlan::tex_size(sw, sh, 0);
            let show_src = [
                plan.vp_left as f32 * 0.5 / w0,
                plan.vp_top as f32 * 0.5 / h0,
                (plan.vp_left + plan.vp_w) as f32 * 0.5 / w0,
                (plan.vp_top + plan.vp_h) as f32 * 0.5 / h0,
            ];
            let show = GlassShowConstants {
                u_src: show_src,
                u_lim: plan.u_lim(0, edges.contained),
                u_size: [plan.vp_w as f32, plan.vp_h as f32],
                u_radius: req.corner_radius * ppp,
                u_opacity: req.opacity.clamp(0.0, 1.0),
                u_saturate: req.saturate,
                u_contrast: req.contrast,
                u_fade: edges.fade * ppp,
                u_bright: edges.bright,
                u_feather: edges.feather * ppp,
                _pad: [0.0; 3],
            };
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
            let srv_opt = [Some(pyr.levels[0].srv.clone())];
            self.context.PSSetShaderResources(0, Some(&srv_opt));
            self.context.Draw(3, 0);
            self.context.PSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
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
        if let Some(ref mut krt) = self.kawarp_rt {
            if krt.cached.is_some_and(|c| c.tex_a == id || c.tex_b == id) {
                krt.last_rendered_at = None;
            }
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

        if let Some([x, y]) = delta.pos {
            self.mutable_texture_ids.insert(id);
            if let Some(existing) = self.textures.get_mut(&id) {
                let x_u32 = x as u32;
                let y_u32 = y as u32;
                if x_u32 + width_u32 <= existing.width
                    && y_u32 + height_u32 <= existing.height
                {
                    let dst_box = D3D11_BOX {
                        left: x_u32,
                        top: y_u32,
                        front: 0,
                        right: x_u32 + width_u32,
                        bottom: y_u32 + height_u32,
                        back: 1,
                    };
                    if existing.mutable {
                        // SAFETY: Subresource update box stays strictly within existing mutable texture bounds.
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
                        self.texture_upload_gen = self.texture_upload_gen.wrapping_add(1).max(1);
                        existing.upload_gen = self.texture_upload_gen;
                        return Ok(());
                    }

                    // Partial delta arrived for a previously IMMUTABLE texture (e.g., IconAtlas):
                    // promote it once to a 1-mip D3D11_USAGE_DEFAULT SRV-only texture preserving
                    // mip 0 contents via GPU CopySubresourceRegion before applying the patch.
                    let promo_desc = D3D11_TEXTURE2D_DESC {
                        Width: existing.width,
                        Height: existing.height,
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
                    let mut promo_tex: Option<ID3D11Texture2D> = None;
                    let mut promo_srv: Option<ID3D11ShaderResourceView> = None;
                    // SAFETY: Promotes existing texture mip 0 to D3D11_USAGE_DEFAULT with identical dimensions and format.
                    unsafe {
                        self.device
                            .CreateTexture2D(&promo_desc, None, Some(&mut promo_tex))?;
                        let promo_tex_obj = promo_tex.ok_or(D3d11Error::EmptySwapChain)?;
                        self.context.CopySubresourceRegion(
                            &promo_tex_obj,
                            0,
                            0,
                            0,
                            0,
                            &existing.texture,
                            0,
                            None,
                        );
                        self.context.UpdateSubresource(
                            &promo_tex_obj,
                            0,
                            Some(&dst_box),
                            self.scratch_rgba.as_ptr().cast(),
                            row_pitch,
                            0,
                        );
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
                        self.device.CreateShaderResourceView(
                            &promo_tex_obj,
                            Some(&srv_desc),
                            Some(&mut promo_srv),
                        )?;
                        let promo_srv_obj = promo_srv.ok_or(D3d11Error::EmptySwapChain)?;
                        existing.texture = promo_tex_obj;
                        existing.srv = promo_srv_obj;
                        existing.byte_size = texture_byte_size(existing.width, existing.height, 1);
                        existing.mutable = true;
                        existing.nearest = nearest;
                        self.texture_upload_gen = self.texture_upload_gen.wrapping_add(1).max(1);
                        existing.upload_gen = self.texture_upload_gen;
                    }
                    return Ok(());
                }
            }
        }

        let is_font = matches!(delta.image, egui::ImageData::Font(_));
        let previously_mutable = self.mutable_texture_ids.contains(&id);
        let gen_mips =
            !previously_mutable && should_generate_mipmaps(delta, width_u32, height_u32, nearest);
        let mip_levels = if gen_mips { 2 } else { 1 };
        let mutable = is_font || delta.pos.is_some() || mip_levels == 1 || previously_mutable;
        let tex_desc = D3D11_TEXTURE2D_DESC {
            Width: width_u32,
            Height: height_u32,
            MipLevels: mip_levels,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: if mutable {
                D3D11_USAGE_DEFAULT
            } else {
                D3D11_USAGE_IMMUTABLE
            },
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };

        let mip1 = if gen_mips {
            Some(downsample_rgba_2x2(&self.scratch_rgba, width_u32, height_u32))
        } else {
            None
        };

        let mut texture: Option<ID3D11Texture2D> = None;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        // SAFETY: Initial texture data matches exact mip dimensions and `SysMemPitch` for each slice.
        unsafe {
            if let Some((mip1_w, _mip1_h, ref mip1_rgba)) = mip1 {
                let init_data = [
                    D3D11_SUBRESOURCE_DATA {
                        pSysMem: self.scratch_rgba.as_ptr().cast(),
                        SysMemPitch: row_pitch,
                        SysMemSlicePitch: 0,
                    },
                    D3D11_SUBRESOURCE_DATA {
                        pSysMem: mip1_rgba.as_ptr().cast(),
                        SysMemPitch: mip1_w * 4,
                        SysMemSlicePitch: 0,
                    },
                ];
                self.device.CreateTexture2D(
                    &tex_desc,
                    Some(init_data.as_ptr()),
                    Some(&mut texture),
                )?;
            } else {
                let init_data = D3D11_SUBRESOURCE_DATA {
                    pSysMem: self.scratch_rgba.as_ptr().cast(),
                    SysMemPitch: row_pitch,
                    SysMemSlicePitch: 0,
                };
                self.device
                    .CreateTexture2D(&tex_desc, Some(&init_data), Some(&mut texture))?;
            }
            let texture_obj = texture.ok_or(D3d11Error::EmptySwapChain)?;
            let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_SRV {
                        MostDetailedMip: 0,
                        MipLevels: mip_levels,
                    },
                },
            };
            self.device
                .CreateShaderResourceView(&texture_obj, Some(&srv_desc), Some(&mut srv))?;
            let srv_obj = srv.ok_or(D3d11Error::EmptySwapChain)?;
            self.texture_upload_gen = self.texture_upload_gen.wrapping_add(1).max(1);
            self.textures.insert(
                id,
                D3d11Texture {
                    texture: texture_obj,
                    srv: srv_obj,
                    width: width_u32,
                    height: height_u32,
                    byte_size: texture_byte_size(width_u32, height_u32, mip_levels),
                    nearest,
                    mutable,
                    upload_gen: self.texture_upload_gen,
                },
            );
        }

        Ok(())
    }
}

/// Computes a half-resolution 2x2 RGBA box-filtered mip slice (`(w / 2).max(1) x (h / 2).max(1)`).
pub(crate) fn downsample_rgba_2x2(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if w == 0 || h == 0 || src.len() < expected {
        return (0, 0, Vec::new());
    }
    let dst_w = (w / 2).max(1);
    let dst_h = (h / 2).max(1);
    let src_w = w as usize;
    let src_h = h as usize;
    let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    for dy in 0..(dst_h as usize) {
        let sy0 = (dy * 2).min(src_h - 1);
        let sy1 = (dy * 2 + 1).min(src_h - 1);
        let row0 = sy0 * src_w * 4;
        let row1 = sy1 * src_w * 4;
        let dst_row = dy * (dst_w as usize) * 4;
        for dx in 0..(dst_w as usize) {
            let sx0 = (dx * 2).min(src_w - 1) * 4;
            let sx1 = (dx * 2 + 1).min(src_w - 1) * 4;
            let out = dst_row + dx * 4;
            for c in 0..4 {
                let sum = src[row0 + sx0 + c] as u16
                    + src[row0 + sx1 + c] as u16
                    + src[row1 + sx0 + c] as u16
                    + src[row1 + sx1 + c] as u16;
                dst[out + c] = ((sum + 2) >> 2) as u8;
            }
        }
    }
    (dst_w, dst_h, dst)
}

fn should_generate_mipmaps(
    delta: &egui::epaint::ImageDelta,
    w: u32,
    h: u32,
    nearest: bool,
) -> bool {
    delta.pos.is_none()
        && matches!(delta.image, egui::ImageData::Color(_))
        && w >= 128
        && h >= 128
        && !nearest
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
        MaxLOD: D3D11_FLOAT32_MAX,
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
        self.gpu_profiler = None;
        self.glass_pyramid = None;
        self.kawarp_rt = None;
        self.rtv = None;
        self.back_buffer = None;
        self.vertex_buffer = None;
        self.index_buffer = None;
    }
}

#[cfg(test)]
fn kawarp_grid_pos(vid: u32) -> [f32; 2] {
    let k = vid % 6;
    let q = vid / 6;
    let cx = u32::from(matches!(k, 1 | 4 | 5)) as f32;
    let cy = u32::from(matches!(k, 2 | 3 | 5)) as f32;
    let gx = (q % KAWARP_GRID) as f32;
    let gy = (q / KAWARP_GRID) as f32;
    [(gx + cx) / KAWARP_GRID as f32, (gy + cy) / KAWARP_GRID as f32]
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
    fn kawarp_vertex_grid_math_matches_64x64_procedural_24576_vertices() {
        assert_eq!(KAWARP_GRID, 64);
        assert_eq!(KAWARP_VERTEX_COUNT, 24_576);
        assert_eq!(kawarp_grid_pos(0), [0.0, 0.0]);
        assert_eq!(kawarp_grid_pos(5), [1.0 / 64.0, 1.0 / 64.0]);
        assert_eq!(kawarp_grid_pos(KAWARP_VERTEX_COUNT - 1), [1.0, 1.0]);

        let mut total_area = 0.0_f64;
        for quad in 0..(KAWARP_GRID * KAWARP_GRID) {
            let base = quad * 6;
            for tri in [[0, 1, 2], [3, 4, 5]] {
                let a = kawarp_grid_pos(base + tri[0]);
                let b = kawarp_grid_pos(base + tri[1]);
                let c = kawarp_grid_pos(base + tri[2]);
                for p in [a, b, c] {
                    assert!((0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]));
                }
                let area2 = ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs();
                assert!(area2 > 0.0, "quad {quad} produced degenerate triangle");
                total_area += area2 as f64 * 0.5;
            }
        }
        assert!((total_area - 1.0).abs() < 1e-6);
    }

    #[test]
    fn pyramid_levels_match_half_through_one_eighth_swapchain_dims() {
        assert_eq!(GLASS_LEVELS, 3);
        assert_eq!(size_of::<GlassPassConstants>(), 48);
        assert_eq!(size_of::<GlassShowConstants>(), 80);
        assert_eq!(size_of::<KawarpConstants>(), 48);
        let dims: Vec<(u32, u32)> = (0..GLASS_LEVELS)
            .map(|i| pyramid_level_dims(1920, 1080, i))
            .collect();
        assert_eq!(dims, vec![(960, 540), (480, 270), (240, 135)]);
        // Half-res entry and 1x1 minimum clamping on tiny/degenerate inputs.
        assert_eq!(pyramid_level_dims(1, 1, 0), (1, 1));
        assert_eq!(pyramid_level_dims(0, 0, 0), (1, 1));
        assert_eq!(pyramid_level_dims(3, 2, 0), (1, 1));
        assert_eq!(pyramid_level_dims(3, 2, 2), (1, 1));
    }

    #[test]
    fn dual_kawase_n_offset_snap_and_u_lim_math_match_reference() {
        // Better-YTM floating player bar: blur_px = 16.0 at 1.0x DPI -> sigma = 16.0, clamped to GLASS_LEVELS = 3, snap = 8.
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

        assert_eq!(plan.n, 3);
        assert_eq!(plan.snap, 8);
        assert!((plan.offset - 2.0).abs() < 1e-5);
        assert_eq!(plan.pad, 40 + 16);
        assert_eq!(plan.x0 % plan.snap, 0);
        assert_eq!(plan.y0 % plan.snap, 0);
        assert_eq!(plan.x0, 0);
        assert_eq!(plan.x1, 1920);
        assert_eq!(plan.y0, ((982 - 56) / 8) * 8);
        assert_eq!(plan.y1, 1080);
        // Entry pass downsamples panel sub-rect to exact half-res ((rect_w / 2).max(1) x (rect_h / 2).max(1)).
        let (a0, b0, c0, d0) = plan.level_region(0);
        assert_eq!(c0 - a0, ((plan.x1 - plan.x0) / 2).max(1));
        assert_eq!(d0 - b0, ((plan.y1 - plan.y0) / 2).max(1));
        assert!(
            (plan.x1 - plan.x0) * (plan.y1 - plan.y0) < (1920 * 1080) / 4,
            "sub-region must stay scoped to bar + halo, never full-screen"
        );

        // Uncontained u_lim insets half a texel inside the rendered sub-region at every level.
        for lv in 0..plan.n {
            let src = plan.src_box(lv);
            let lim = plan.u_lim(lv, false);
            assert!(lim[0] > src[0] && lim[2] < src[2]);
            assert!(lim[1] > src[1] && lim[3] < src[3]);
            assert!(lim[0] <= lim[2] && lim[1] <= lim[3]);
        }

        // Contained frost sets pad = 0, caps at GLASS_LEVELS = 3 (max 6 passes), and clamps u_lim strictly inside panel box.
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
        assert_eq!(contained.n, 3);
        assert_eq!(contained.snap, 8);
        let lim0 = contained.u_lim(0, true);
        let (w0, h0) = KawasePlan::tex_size(1920, 1080, 0);
        assert!((lim0[0] - ((125.0 * 0.5 + 0.5) / w0)).abs() < 1e-5);
        assert!((lim0[2] - ((625.0 * 0.5 - 0.5) / w0)).abs() < 1e-5);
        assert!((lim0[1] - ((250.0 * 0.5 + 0.5) / h0)).abs() < 1e-5);
        assert!((lim0[3] - ((325.0 * 0.5 - 0.5) / h0)).abs() < 1e-5);

        // Small blur (sigma = 1.2) -> n = 1, offset = 0.8; mid blur (sigma = 10.0) -> n = 3, offset = 10/6;
        // strong blur (sigma = 42) -> clamped to GLASS_LEVELS = 3 (6 passes), offset = 2.0.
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

        let mid_high = compute_kawase_plan(
            egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(120.0, 40.0)),
            full_scissor(1280, 720),
            10.0,
            1.0,
            1.0,
            [1280, 720],
            false,
        )
        .expect("mid-high blur");
        assert_eq!(mid_high.n, 3);
        assert!((mid_high.offset - (10.0 / 6.0)).abs() < 1e-5);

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
        assert_eq!(strong.n, 3);
        assert!((strong.offset - 2.0).abs() < 1e-5);
    }

    #[test]
    fn sub_rect_mip_viewports_stay_within_texture_bounds_for_edge_tiny_and_full_panels() {
        let screens = [
            [1920_u32, 1080],
            [1366, 768],
            [1919, 1079],
            [65, 33],
            [17, 9],
            [3, 2],
        ];
        for [sw_u, sh_u] in screens {
            let (sw, sh) = (sw_u as i32, sh_u as i32);
            let sc = full_scissor(sw, sh);
            let rects = [
                // Full-window panel
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(sw as f32, sh as f32)),
                // Tiny 1x1 center panel
                egui::Rect::from_min_size(
                    egui::pos2((sw / 2) as f32, (sh / 2) as f32),
                    egui::vec2(1.0, 1.0),
                ),
                // Tiny 1x1 bottom-right edge panel (non-divisible mip tail, e.g. 1079..1080 -> lv3 th=67)
                egui::Rect::from_min_max(
                    egui::pos2((sw - 1).max(0) as f32, (sh - 1).max(0) as f32),
                    egui::pos2(sw as f32, sh as f32),
                ),
                // Partially off-screen bottom-right panel
                egui::Rect::from_min_max(
                    egui::pos2((sw - 6).max(0) as f32, (sh - 6).max(0) as f32),
                    egui::pos2((sw + 40) as f32, (sh + 40) as f32),
                ),
                // Partially off-screen top-left panel
                egui::Rect::from_min_max(egui::pos2(-25.0, -25.0), egui::pos2(2.0, 2.0)),
            ];
            for rect in rects {
                for contained in [false, true] {
                    for blur_px in [2.0_f32, 16.0, 32.0, 64.0] {
                        let plan = compute_kawase_plan(
                            rect,
                            sc,
                            blur_px,
                            1.0,
                            1.0,
                            [sw_u, sh_u],
                            contained,
                        )
                        .expect("visible panel plan");
                        assert!((1..=GLASS_LEVELS).contains(&plan.n));
                        // 1 blit + (n - 1) down + (n - 1) up + 1 show <= 6 passes/panel at 144 Hz scroll.
                        assert!(2 * plan.n <= 6);
                        assert!(0 <= plan.x0 && plan.x0 < plan.x1 && plan.x1 <= sw);
                        assert!(0 <= plan.y0 && plan.y0 < plan.y1 && plan.y1 <= sh);
                        let copy_w = (plan.x1 - plan.x0) as u32;
                        let copy_h = (plan.y1 - plan.y0) as u32;
                        for copy_size in [[copy_w, copy_h], [sw_u, sh_u]] {
                            let (_, bb_lim) = plan.copy_tex_src_and_lim(copy_size, contained);
                            assert!(
                                bb_lim[0] >= 0.0
                                    && bb_lim[2] <= copy_w as f32 / copy_size[0] as f32
                                    && bb_lim[0] <= bb_lim[2]
                            );
                            assert!(
                                bb_lim[1] >= 0.0
                                    && bb_lim[3] <= copy_h as f32 / copy_size[1] as f32
                                    && bb_lim[1] <= bb_lim[3]
                            );
                        }
                        for lv in 0..GLASS_LEVELS {
                            let (tw, th) = pyramid_level_dims(sw_u, sh_u, lv);
                            let (ax, ay, cx, cy) = plan.level_region(lv);
                            assert!(
                                0 <= ax && ax < cx && cx <= tw as i32,
                                "x viewport [{ax}..{cx}] out of [0..{tw}] on {sw}x{sh} lv {lv}"
                            );
                            assert!(
                                0 <= ay && ay < cy && cy <= th as i32,
                                "y viewport [{ay}..{cy}] out of [0..{th}] on {sw}x{sh} lv {lv}"
                            );
                            let lim = plan.u_lim(lv, contained);
                            assert!(0.0 <= lim[0] && lim[0] <= lim[2] && lim[2] <= 1.0);
                            assert!(0.0 <= lim[1] && lim[1] <= lim[3] && lim[3] <= 1.0);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn half_res_kawarp_sizing_composite_plan_and_dither_prevent_banding_and_coarse_grain() {
        use crate::ui::classic::backdrop::KAWARP_DEFAULT_DITHER;

        assert_eq!(kawarp_rt_dims(1920, 1080), (480, 270));
        assert_eq!(kawarp_rt_dims(2560, 1440), (640, 360));
        assert_eq!(kawarp_rt_dims(1919, 1079), (479, 269));
        assert_eq!(kawarp_rt_dims(64, 64), (16, 16));
        assert_eq!(kawarp_rt_dims(80, 40), (20, 10));
        assert_eq!(kawarp_rt_dims(1, 1), (1, 1));
        assert_eq!(kawarp_rt_dims(0, 0), (1, 1));

        let mk_req = |rect: egui::Rect, alpha: f32, dither: f32| KawarpRequest {
            rect,
            tex_a: egui::TextureId::Managed(1),
            tex_b: egui::TextureId::Managed(2),
            blend: 1.0,
            time: 0.0,
            intensity: 0.0,
            scale: 1.0,
            saturation: 1.0,
            dim: 1.0,
            contrast: 1.0,
            dither,
            rotate: 0.0,
            alpha,
        };

        let full_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let sc = full_scissor(1920, 1080);

        // Full-window opaque (alpha >= 0.999) skips ClearRenderTargetView and uses opaque_blend_state.
        let req_opaque = mk_req(full_rect, 0.999, KAWARP_DEFAULT_DITHER);
        assert!(kawarp_is_full_window_opaque(&req_opaque, sc, 1.0, [1920, 1080]));
        let p_opaque = compute_kawarp_composite(&req_opaque, 1.0, [1920, 1080]);
        assert_eq!((p_opaque.pass_w, p_opaque.pass_h), (480, 270));
        assert_eq!(p_opaque.u_src, [0.0, 0.0, 1.0, 1.0]);
        assert!(p_opaque.opaque);
        assert_eq!(p_opaque.u_alpha, 1.0);
        assert!((p_opaque.u_dither - 1.0 / 255.0).abs() < 1e-7);

        // Translucent outer backdrop (e.g. Apple Music Refine alpha = 0.45) keeps clear + blend_state
        // and preserves exact 1-LSB premultiplied RPDF dither in quarter-res UNORM8.
        let req_amr = mk_req(full_rect, 0.45, KAWARP_DEFAULT_DITHER);
        assert!(!kawarp_is_full_window_opaque(&req_amr, sc, 1.0, [1920, 1080]));
        let p_amr = compute_kawarp_composite(&req_amr, 1.0, [1920, 1080]);
        assert!(!p_amr.opaque);
        assert!((p_amr.u_alpha - 0.45).abs() < 1e-6);
        assert!((p_amr.u_dither * p_amr.u_alpha - 1.0 / 255.0).abs() < 1e-7);

        // Partial scissor or sub-rect never skips full-window ClearRenderTargetView and clamps u_lim inside sub-viewport.
        let clipped_sc = RECT {
            left: 0,
            top: 200,
            right: 1920,
            bottom: 1080,
        };
        assert!(!kawarp_is_full_window_opaque(&req_opaque, clipped_sc, 1.0, [1920, 1080]));
        let sub_req = mk_req(
            egui::Rect::from_min_size(egui::pos2(0.0, 300.0), egui::vec2(600.0, 400.0)),
            1.0,
            0.0,
        );
        assert!(!kawarp_is_full_window_opaque(&sub_req, sc, 1.0, [1920, 1080]));
        let p_sub = compute_kawarp_composite(&sub_req, 1.0, [1920, 1080]);
        assert_eq!((p_sub.pass_w, p_sub.pass_h), (150, 100));
        assert!(p_sub.u_lim[2] < p_sub.u_src[2] && p_sub.u_lim[3] < p_sub.u_src[3]);
        assert_eq!(p_sub.u_dither, 0.0);
    }

    #[test]
    fn kawarp_rt_cache_hits_on_scroll_frames_and_invalidates_on_interval_or_structural_change() {
        let base = KawarpCacheState {
            tex_a: egui::TextureId::Managed(1),
            tex_b: egui::TextureId::Managed(2),
            pass_w: 480,
            pass_h: 270,
            blend: 1.0,
            intensity: 0.45,
            saturation: 1.3,
            dim: 0.72,
            contrast: 1.05,
            rotate: 0.1,
            alpha: 1.0,
            time: 10.0,
            scale: 1.0,
        };
        let t0 = Instant::now();

        // (a) Fresh allocation / invalidated RT always redraws.
        assert!(kawarp_needs_redraw(None, None, &base, t0));
        assert!(kawarp_needs_redraw(None, Some(&base), &base, t0));

        // Scroll/UI frames (< 55ms): even with time/scale advancing, cache hits until 55ms (~18 Hz).
        assert_eq!(KAWARP_REDRAW_INTERVAL, Duration::from_millis(55));
        for ms in [7, 14, 21, 28, 35, 42, 49, 54] {
            let mut next = base;
            next.time += ms as f32 * 0.001;
            next.scale += 0.01;
            assert!(
                !kawarp_needs_redraw(Some(t0), Some(&base), &next, t0 + Duration::from_millis(ms)),
                "expected cache hit at +{ms}ms"
            );
        }

        // (c) At >= 55ms: redraws only if time or scale changed; stays cached when paused/static.
        assert!(!kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &base,
            t0 + KAWARP_REDRAW_INTERVAL
        ));
        let mut time_adv = base;
        time_adv.time += 0.04;
        assert!(kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &time_adv,
            t0 + KAWARP_REDRAW_INTERVAL
        ));
        let mut scale_adv = base;
        scale_adv.scale += 0.02;
        assert!(kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &scale_adv,
            t0 + KAWARP_REDRAW_INTERVAL
        ));

        // Sub-epsilon float jitter (<= 1e-4) within 40ms stays a cache hit.
        let mut tiny_jitter = base;
        tiny_jitter.blend += 5e-5;
        tiny_jitter.alpha -= 5e-5;
        assert!(!kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &tiny_jitter,
            t0 + Duration::from_millis(7)
        ));

        // (b) Structural / cover / visual changes redraw immediately even within 1ms.
        let t_fast = t0 + Duration::from_millis(1);
        type CacheMutator = fn(&mut KawarpCacheState);
        let structural_cases: [(&str, CacheMutator); 11] = [
            ("tex_a", |s| s.tex_a = egui::TextureId::Managed(9)),
            ("tex_b", |s| s.tex_b = egui::TextureId::Managed(9)),
            ("pass_w", |s| s.pass_w = 320),
            ("pass_h", |s| s.pass_h = 180),
            ("blend", |s| s.blend -= 0.01),
            ("intensity", |s| s.intensity += 0.01),
            ("saturation", |s| s.saturation += 0.01),
            ("dim", |s| s.dim -= 0.01),
            ("contrast", |s| s.contrast += 0.01),
            ("rotate", |s| s.rotate += 0.01),
            ("alpha", |s| s.alpha -= 0.01),
        ];
        for (label, mutate) in structural_cases {
            let mut next = base;
            mutate(&mut next);
            assert!(
                kawarp_needs_redraw(Some(t0), Some(&base), &next, t_fast),
                "expected immediate redraw when {label} changes"
            );
        }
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

    #[test]
    fn flip_discard_backbuffer_supports_direct_sub_rect_copy_subresource_region() {
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_USAGE_STAGING,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("bong_d3d11_subrect_test"),
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                None,
                None,
            )
            .expect("hidden test HWND");
            let mut renderer = D3d11Renderer::new(hwnd.0 as isize, 64, 64).expect("D3D11 renderer");
            renderer
                .ensure_glass_pyramid(16, 16)
                .expect("panel-sized glass pyramid");
            let bb = renderer.back_buffer.clone().expect("back_buffer");
            let rtv = renderer.rtv.clone().expect("rtv");
            let pyr = renderer.glass_pyramid.as_ref().expect("pyr");
            assert_eq!(pyr.copy_size, [16, 16]);
            let copy_tex = pyr.copy_tex.clone();

            renderer
                .context
                .ClearRenderTargetView(&rtv, &[0.25, 0.5, 0.75, 1.0]);
            renderer.context.OMSetRenderTargets(None, None);
            let sub_box = D3D11_BOX {
                left: 16,
                top: 16,
                front: 0,
                right: 32,
                bottom: 32,
                back: 1,
            };
            renderer.context.CopySubresourceRegion(
                &copy_tex,
                0,
                0,
                0,
                0,
                &bb,
                0,
                Some(&sub_box),
            );

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            renderer
                .device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .expect("staging 1x1");
            let staging = staging.expect("staging tex");
            let px_box = D3D11_BOX {
                left: 4,
                top: 4,
                front: 0,
                right: 5,
                bottom: 5,
                back: 1,
            };
            renderer.context.CopySubresourceRegion(
                &staging,
                0,
                0,
                0,
                0,
                &copy_tex,
                0,
                Some(&px_box),
            );
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            renderer
                .context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .expect("map staging");
            let rgba = *(mapped.pData as *const [u8; 4]);
            renderer.context.Unmap(&staging, 0);
            drop(renderer);
            let _ = DestroyWindow(hwnd);

            assert!((rgba[0] as i32 - 64).abs() <= 1, "R mismatch: {rgba:?}");
            assert!((rgba[1] as i32 - 128).abs() <= 1, "G mismatch: {rgba:?}");
            assert!((rgba[2] as i32 - 191).abs() <= 1, "B mismatch: {rgba:?}");
            assert_eq!(rgba[3], 255, "A mismatch: {rgba:?}");
        }
    }

    #[test]
    fn half_res_kawarp_rt_lazily_allocates_composites_onto_backbuffer_and_releases_on_resize_and_hide() {
        use std::sync::Arc;
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_USAGE_STAGING,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("bong_d3d11_half_kawarp_test"),
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                None,
                None,
            )
            .expect("hidden test HWND");
            let mut renderer = D3d11Renderer::new(hwnd.0 as isize, 64, 64).expect("D3D11 renderer");
            assert!(
                renderer.kawarp_rt.is_none(),
                "half-res Kawarp RT must stay unallocated until first Kawarp pass"
            );
            assert!(
                renderer.kawarp_vs.is_none() && renderer.kawarp_ps.is_none(),
                "Kawarp shaders must stay lazy-uncompiled until first Kawarp draw"
            );

            let tex_a = egui::TextureId::Managed(10);
            let tex_b = egui::TextureId::Managed(11);
            let img_a = egui::ColorImage::new([2, 2], egui::Color32::from_rgb(200, 100, 50));
            let img_b = egui::ColorImage::new([2, 2], egui::Color32::from_rgb(40, 180, 220));
            let mut delta = egui::TexturesDelta::default();
            delta.set.push((
                tex_a,
                egui::epaint::ImageDelta::full(img_a, egui::TextureOptions::LINEAR),
            ));
            delta.set.push((
                tex_b,
                egui::epaint::ImageDelta::full(img_b, egui::TextureOptions::LINEAR),
            ));
            renderer.apply_textures_delta(&delta).expect("upload test covers");

            let staging_desc = D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging: Option<ID3D11Texture2D> = None;
            renderer
                .device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .expect("staging 1x1");
            let staging = staging.expect("staging tex");

            let read_tex_px = |r: &D3d11Renderer, src: &ID3D11Texture2D, cx: u32, cy: u32| -> [u8; 4] {
                let px_box = D3D11_BOX {
                    left: cx,
                    top: cy,
                    front: 0,
                    right: cx + 1,
                    bottom: cy + 1,
                    back: 1,
                };
                r.context
                    .CopySubresourceRegion(&staging, 0, 0, 0, 0, src, 0, Some(&px_box));
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                r.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .expect("map staging");
                let rgba = *(mapped.pData as *const [u8; 4]);
                r.context.Unmap(&staging, 0);
                rgba
            };

            let mk_req = |w: f32, h: f32, alpha: f32| KawarpRequest {
                rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h)),
                tex_a,
                tex_b,
                blend: 1.0,
                time: 0.0,
                intensity: 0.0,
                scale: 1.0,
                saturation: 1.0,
                dim: 1.0,
                contrast: 1.0,
                dither: 0.0,
                rotate: 0.0,
                alpha,
            };
            let mk_prim = |w: f32, h: f32, alpha: f32| -> Vec<egui::ClippedPrimitive> {
                let req = mk_req(w, h, alpha);
                vec![egui::ClippedPrimitive {
                    clip_rect: req.rect,
                    primitive: egui::epaint::Primitive::Callback(egui::epaint::PaintCallback {
                        rect: req.rect,
                        callback: Arc::new(req),
                    }),
                }]
            };

            // Non-Kawarp frame keeps half-res Kawarp RT and Kawarp shaders unallocated.
            let empty_delta = egui::TexturesDelta::default();
            renderer
                .render([0.0, 0.0, 0.0, 1.0], 1.0, &[], &empty_delta)
                .expect("empty frame");
            assert!(renderer.kawarp_rt.is_none());
            assert!(renderer.kawarp_vs.is_none() && renderer.kawarp_ps.is_none());

            // 1. Opaque pass (alpha >= 0.999) allocates 16x16 quarter-res RT, lazily compiles Kawarp shaders,
            // and overwrites magenta backbuffer (sampled before FLIP_DISCARD Present() discards swapchain buffer 0).
            let rtv = renderer.rtv.clone().expect("rtv");
            renderer
                .context
                .ClearRenderTargetView(&rtv, &[1.0, 0.0, 1.0, 1.0]);
            renderer
                .render_kawarp(&rtv, mk_req(64.0, 64.0, 0.999), full_scissor(64, 64), 1.0)
                .expect("render opaque kawarp");
            assert!(
                renderer.kawarp_vs.is_some() && renderer.kawarp_ps.is_some(),
                "first Kawarp draw must lazily create kawarp_vs and kawarp_ps"
            );
            assert_eq!(renderer.kawarp_rt.as_ref().map(|rt| rt.size), Some([16, 16]));
            let first_render_at = renderer
                .kawarp_rt
                .as_ref()
                .and_then(|rt| rt.last_rendered_at)
                .expect("first Kawarp render timestamp");
            let bb = renderer.back_buffer.as_ref().expect("back_buffer");
            let opaque_px = read_tex_px(&renderer, bb, 32, 32);
            assert!((opaque_px[0] as i32 - 200).abs() <= 2, "opaque R: {opaque_px:?}");
            assert!((opaque_px[1] as i32 - 100).abs() <= 2, "opaque G: {opaque_px:?}");
            assert!((opaque_px[2] as i32 - 50).abs() <= 2, "opaque B: {opaque_px:?}");
            assert_eq!(opaque_px[3], 255);

            // Immediate follow-up frame with advancing time hits the 24 FPS cache (skips step 1) and still blits.
            let mut cached_req = mk_req(64.0, 64.0, 0.999);
            cached_req.time = 0.007;
            renderer
                .context
                .ClearRenderTargetView(&rtv, &[0.0, 1.0, 0.0, 1.0]);
            renderer
                .render_kawarp(&rtv, cached_req, full_scissor(64, 64), 1.0)
                .expect("render cached kawarp blit");
            assert_eq!(
                renderer.kawarp_rt.as_ref().and_then(|rt| rt.last_rendered_at),
                Some(first_render_at),
                "cache hit within 40ms must skip step 1 redraw"
            );
            let bb = renderer.back_buffer.as_ref().expect("back_buffer");
            let cached_px = read_tex_px(&renderer, bb, 32, 32);
            assert!((cached_px[0] as i32 - 200).abs() <= 2, "cached R: {cached_px:?}");
            assert!((cached_px[1] as i32 - 100).abs() <= 2, "cached G: {cached_px:?}");
            assert!((cached_px[2] as i32 - 50).abs() <= 2, "cached B: {cached_px:?}");

            // 2. Translucent pass (alpha = 0.5) premultiplied-blends quarter-res RT over blue [0, 0, 128].
            renderer
                .context
                .ClearRenderTargetView(&rtv, &[0.0, 0.0, 128.0 / 255.0, 1.0]);
            renderer
                .render_kawarp(&rtv, mk_req(64.0, 64.0, 0.5), full_scissor(64, 64), 1.0)
                .expect("render translucent kawarp");
            let bb = renderer.back_buffer.as_ref().expect("back_buffer");
            let blend_px = read_tex_px(&renderer, bb, 32, 32);
            // Expected: src_premul (100, 50, 25) + dst (0, 0, 128) * 0.5 = (100, 50, 89).
            assert!((blend_px[0] as i32 - 100).abs() <= 2, "blend R: {blend_px:?}");
            assert!((blend_px[1] as i32 - 50).abs() <= 2, "blend G: {blend_px:?}");
            assert!((blend_px[2] as i32 - 89).abs() <= 2, "blend B: {blend_px:?}");
            drop(rtv);

            // 3. resize() releases cached quarter-res RT immediately, then full render() re-caches at 20x10.
            renderer.resize(80, 40).expect("resize 80x40");
            assert!(renderer.kawarp_rt.is_none(), "resize() must drop cached Kawarp RT");
            renderer
                .render(
                    [0.0, 0.0, 0.0, 1.0],
                    1.0,
                    &mk_prim(80.0, 40.0, 1.0),
                    &empty_delta,
                )
                .expect("render after resize");
            assert_eq!(renderer.kawarp_rt.as_ref().map(|rt| rt.size), Some([20, 10]));
            let krt_tex = &renderer.kawarp_rt.as_ref().expect("kawarp_rt")._tex;
            let quarter_px = read_tex_px(&renderer, krt_tex, 10, 5);
            assert!((quarter_px[0] as i32 - 200).abs() <= 2, "quarter-res R: {quarter_px:?}");
            assert_eq!(quarter_px[3], 255);

            // 4. set_hidden(true) releases cached half-res RT immediately.
            renderer.set_hidden(true);
            assert!(
                renderer.kawarp_rt.is_none(),
                "set_hidden(true) must drop cached Kawarp RT"
            );

            drop(renderer);
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn renderer_hard_locks_minimum_power_gpu_0() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        assert_eq!(D3D11_GPU_PREFERENCE, DXGI_GPU_PREFERENCE_MINIMUM_POWER);

        unsafe {
            let factory2: IDXGIFactory2 = CreateDXGIFactory1().expect("DXGI factory");
            let expected_adapter: IDXGIAdapter1 = match factory2.cast::<IDXGIFactory6>() {
                Ok(factory6) => factory6
                    .EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
                    .expect("MINIMUM_POWER GPU 0"),
                Err(_) => factory2.EnumAdapters1(0).expect("fallback adapter 0"),
            };
            let expected_desc = expected_adapter.GetDesc1().expect("expected adapter desc");
            let expected_len = expected_desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(expected_desc.Description.len());
            let expected_name = String::from_utf16_lossy(&expected_desc.Description[..expected_len]);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("bong_d3d11_gpu0_test"),
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                None,
                None,
            )
            .expect("hidden test HWND");
            let renderer = D3d11Renderer::new(hwnd.0 as isize, 64, 64).expect("D3D11 renderer");

            let dxgi_dev: IDXGIDevice3 = renderer.device.cast().expect("IDXGIDevice3");
            let actual_adapter: IDXGIAdapter = dxgi_dev.GetAdapter().expect("device adapter");
            let actual_desc = actual_adapter.GetDesc().expect("actual adapter desc");

            assert_eq!(renderer.adapter_name(), expected_name);
            assert_eq!(
                (
                    actual_desc.AdapterLuid.LowPart,
                    actual_desc.AdapterLuid.HighPart
                ),
                (
                    expected_desc.AdapterLuid.LowPart,
                    expected_desc.AdapterLuid.HighPart
                ),
                "D3d11Renderer must bind strictly to DXGI_GPU_PREFERENCE_MINIMUM_POWER adapter 0"
            );

            // Triple-buffered FLIP_DISCARD swapchain invariants and Kawarp presence tracking.
            let sc_desc = renderer.swap_chain.GetDesc1().expect("swap chain desc");
            assert_eq!(sc_desc.BufferCount, 3);
            assert_eq!(sc_desc.SwapEffect, DXGI_SWAP_EFFECT_FLIP_DISCARD);
            assert_eq!(sc_desc.BufferUsage, DXGI_USAGE_RENDER_TARGET_OUTPUT);
            assert_eq!(sc_desc.Format, DXGI_FORMAT_R8G8B8A8_UNORM);
            assert!(!renderer.last_frame_had_kawarp());

            let mut renderer = renderer;
            renderer.last_frame_had_kawarp = true;
            assert!(renderer.last_frame_had_kawarp());
            renderer.set_hidden(true);
            assert!(!renderer.last_frame_had_kawarp());

            drop(renderer);
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn gpu_profiler_timestamp_math_and_default_disabled() {
        // 1. Disjoint or zero frequency must be cleanly rejected.
        assert_eq!(
            compute_gpu_frame_timings(true, 12_000_000, 1000, 13000, &[], &[]),
            None
        );
        assert_eq!(
            compute_gpu_frame_timings(false, 0, 1000, 13000, &[], &[]),
            None
        );

        // 2. Frequency conversion: 10 MHz clock -> 10,000 ticks = 1.0 ms.
        let timings = compute_gpu_frame_timings(
            false,
            10_000_000,
            1_000_000,
            1_050_000, // 5.0 ms total
            &[(1_005_000, 1_015_000)], // 1.0 ms kawarp
            &[(1_020_000, 1_035_000), (1_040_000, 1_045_000)], // 1.5 + 0.5 = 2.0 ms glass
        )
        .expect("valid non-disjoint timings");
        assert!((timings.total_ms - 5.0).abs() < 1e-6);
        assert!((timings.kawarp_ms - 1.0).abs() < 1e-6);
        assert!((timings.glass_ms - 2.0).abs() < 1e-6);
        assert!((timings.egui_ms - 2.0).abs() < 1e-6);

        // 3. egui_ms clamps to 0.0 if pass spans slightly exceed total.
        let clamped = compute_gpu_frame_timings(
            false,
            10_000_000,
            100,
            10_100, // 1.0 ms total
            &[(100, 8_100)], // 0.8 ms
            &[(8_100, 13_100)], // 0.5 ms
        )
        .expect("valid clamped timings");
        assert_eq!(clamped.egui_ms, 0.0);

        // 4. Disabled by default when BONG_GPU_PROFILE != "1" -> zero query allocation on renderer.
        if std::env::var("BONG_GPU_PROFILE").ok().as_deref() != Some("1") {
            assert!(!gpu_profile_enabled());
            use windows::Win32::UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
            };
            use windows::core::w;
            unsafe {
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("bong_d3d11_prof_disabled_test"),
                    WS_POPUP,
                    0,
                    0,
                    64,
                    64,
                    None,
                    None,
                    None,
                    None,
                )
                .expect("hidden test HWND");
                let renderer =
                    D3d11Renderer::new(hwnd.0 as isize, 64, 64).expect("D3D11 renderer");
                assert!(renderer.gpu_profiler.is_none());
                drop(renderer);
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    #[test]
    fn should_generate_mipmaps_predicate_filters_album_art_only() {
        let color_full = |w: usize, h: usize| {
            egui::epaint::ImageDelta::full(
                egui::ImageData::Color(std::sync::Arc::new(egui::ColorImage::new(
                    [w, h],
                    egui::Color32::WHITE,
                ))),
                egui::TextureOptions::LINEAR,
            )
        };
        let color_partial = egui::epaint::ImageDelta::partial(
            [0, 0],
            egui::ImageData::Color(std::sync::Arc::new(egui::ColorImage::new(
                [128, 128],
                egui::Color32::WHITE,
            ))),
            egui::TextureOptions::LINEAR,
        );
        let font_full = egui::epaint::ImageDelta::full(
            egui::ImageData::Font(egui::FontImage::new([256, 256])),
            egui::TextureOptions::LINEAR,
        );

        assert!(should_generate_mipmaps(&color_full(128, 128), 128, 128, false));
        assert!(should_generate_mipmaps(&color_full(500, 500), 500, 500, false));
        assert!(!should_generate_mipmaps(&color_full(128, 128), 128, 128, true));
        assert!(!should_generate_mipmaps(&color_full(127, 128), 127, 128, false));
        assert!(!should_generate_mipmaps(&color_full(128, 127), 128, 127, false));
        assert!(!should_generate_mipmaps(&color_full(64, 64), 64, 64, false));
        assert!(!should_generate_mipmaps(&color_partial, 128, 128, false));
        assert!(!should_generate_mipmaps(&font_full, 256, 256, false));
    }

    #[test]
    fn cpu_2x2_box_filter_and_warp_immutable_two_mip_srv_only_texture() {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

        // 4x4 checkerboard of (10, 20, 30, 40) and (50, 60, 70, 80) -> each 2x2 averages to (30, 40, 50, 60).
        let a = [10u8, 20, 30, 40];
        let b = [50u8, 60, 70, 80];
        let mut src_4x4 = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for x in 0..4 {
                src_4x4.extend_from_slice(if (x + y) % 2 == 0 { &a } else { &b });
            }
        }
        let (mw, mh, mip1) = downsample_rgba_2x2(&src_4x4, 4, 4);
        assert_eq!((mw, mh), (2, 2));
        assert_eq!(mip1.len(), 2 * 2 * 4);
        for px in mip1.as_chunks::<4>().0 {
            assert_eq!(*px, [30, 40, 50, 60]);
        }

        // Odd dimensions clamp cleanly without out-of-bounds.
        let (ow, oh, odd_mip) = downsample_rgba_2x2(&vec![255u8; 129 * 129 * 4], 129, 129);
        assert_eq!((ow, oh), (64, 64));
        assert_eq!(odd_mip.len(), 64 * 64 * 4);
        assert!(odd_mip.iter().all(|&v| v == 255));

        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_SINGLETHREADED,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .expect("WARP D3D11 device");
            let dev = device.expect("device instance");

            let mip0 = vec![0x80u8; 128 * 128 * 4];
            let (m1_w, m1_h, mip1) = downsample_rgba_2x2(&mip0, 128, 128);
            assert_eq!((m1_w, m1_h), (64, 64));

            let tex_desc = D3D11_TEXTURE2D_DESC {
                Width: 128,
                Height: 128,
                MipLevels: 2,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let init_data = [
                D3D11_SUBRESOURCE_DATA {
                    pSysMem: mip0.as_ptr().cast(),
                    SysMemPitch: 128 * 4,
                    SysMemSlicePitch: 0,
                },
                D3D11_SUBRESOURCE_DATA {
                    pSysMem: mip1.as_ptr().cast(),
                    SysMemPitch: m1_w * 4,
                    SysMemSlicePitch: 0,
                },
            ];
            let mut tex: Option<ID3D11Texture2D> = None;
            dev.CreateTexture2D(&tex_desc, Some(init_data.as_ptr()), Some(&mut tex))
                .expect("CreateTexture2D immutable 2-mip SRV-only");
            let tex = tex.expect("immutable 2-mip texture");

            let mut actual_tex_desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut actual_tex_desc);
            assert_eq!(actual_tex_desc.MipLevels, 2);
            assert_eq!(actual_tex_desc.Usage, D3D11_USAGE_IMMUTABLE);
            assert_eq!(actual_tex_desc.BindFlags, D3D11_BIND_SHADER_RESOURCE.0 as u32);
            assert_eq!(actual_tex_desc.MiscFlags, 0);

            let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_SRV {
                        MostDetailedMip: 0,
                        MipLevels: 2,
                    },
                },
            };
            let mut srv: Option<ID3D11ShaderResourceView> = None;
            dev.CreateShaderResourceView(&tex, Some(&srv_desc), Some(&mut srv))
                .expect("CreateShaderResourceView with MipLevels = 2");
            let srv = srv.expect("2-mip SRV");

            let mut actual_srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC::default();
            srv.GetDesc(&mut actual_srv_desc);
            assert_eq!(actual_srv_desc.Anonymous.Texture2D.MostDetailedMip, 0);
            assert_eq!(actual_srv_desc.Anonymous.Texture2D.MipLevels, 2);

            let sampler = create_sampler(&dev, D3D11_FILTER_MIN_MAG_MIP_LINEAR)
                .expect("trilinear mip sampler");
            let mut samp_desc = D3D11_SAMPLER_DESC::default();
            sampler.GetDesc(&mut samp_desc);
            assert_eq!(samp_desc.Filter, D3D11_FILTER_MIN_MAG_MIP_LINEAR);
            assert_eq!(samp_desc.MinLOD, 0.0);
            assert_eq!(samp_desc.MaxLOD, D3D11_FLOAT32_MAX);
        }
    }

    #[test]
    fn panel_sized_glass_copy_tex_grows_lazily_and_hidden_shrinks_and_restores_swapchain() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("bong_d3d11_panel_and_hide_test"),
                WS_POPUP,
                0,
                0,
                1920,
                1080,
                None,
                None,
                None,
                None,
            )
            .expect("hidden test HWND");
            let mut renderer =
                D3d11Renderer::new(hwnd.0 as isize, 1920, 1080).expect("D3D11 renderer");

            // 1. Player Bar panel-sized copy_tex is strictly smaller than full-screen 1920x1080.
            let bar_plan = compute_kawase_plan(
                egui::Rect::from_min_max(egui::pos2(0.0, 984.0), egui::pos2(1920.0, 1080.0)),
                full_scissor(1920, 1080),
                18.0,
                0.85,
                1.0,
                [1920, 1080],
                false,
            )
            .expect("player bar plan");
            let bar_w = (bar_plan.x1 - bar_plan.x0) as u32;
            let bar_h = (bar_plan.y1 - bar_plan.y0) as u32;
            renderer
                .ensure_glass_pyramid(bar_w, bar_h)
                .expect("player bar glass pyramid");
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            renderer
                .glass_pyramid
                .as_ref()
                .expect("pyr")
                .copy_tex
                .GetDesc(&mut desc);
            assert_eq!((desc.Width, desc.Height), (bar_w, bar_h));
            assert!(
                desc.Height < 1080 / 4,
                "Player Bar copy_tex height {} must be strictly smaller than full-screen 1080",
                desc.Height
            );
            let (u_src_exact, u_lim_exact) = bar_plan.copy_tex_src_and_lim([bar_w, bar_h], false);
            assert!((u_src_exact[0]).abs() < 1e-6 && (u_src_exact[1]).abs() < 1e-6);
            assert!((u_src_exact[2] - 1.0).abs() < 1e-6 && (u_src_exact[3] - 1.0).abs() < 1e-6);
            assert!(u_lim_exact[0] > 0.0 && u_lim_exact[2] < 1.0);
            assert!(u_lim_exact[1] > 0.0 && u_lim_exact[3] < 1.0);

            // 2. Taller panel lazily grows copy_tex height while keeping pyramid alive.
            renderer
                .ensure_glass_pyramid(bar_w, bar_h + 120)
                .expect("grow copy_tex for taller panel");
            renderer
                .glass_pyramid
                .as_ref()
                .expect("pyr")
                .copy_tex
                .GetDesc(&mut desc);
            assert_eq!((desc.Width, desc.Height), (bar_w, bar_h + 120));
            let (u_src_grown, u_lim_grown) =
                bar_plan.copy_tex_src_and_lim([bar_w, bar_h + 120], false);
            let expected_v_max = bar_h as f32 / (bar_h + 120) as f32;
            assert!((u_src_grown[1]).abs() < 1e-6);
            assert!((u_src_grown[3] - expected_v_max).abs() < 1e-6);
            assert!(u_lim_grown[3] < expected_v_max);

            // 3. Upload a 128x128 cover and verify upload_texture produces immutable 2-mip SRV-only.
            let cover_id = egui::TextureId::Managed(42);
            let mut cover_delta = egui::TexturesDelta::default();
            cover_delta.set.push((
                cover_id,
                egui::epaint::ImageDelta::full(
                    egui::ColorImage::new([128, 128], egui::Color32::from_rgb(120, 180, 240)),
                    egui::TextureOptions::LINEAR,
                ),
            ));
            renderer
                .apply_textures_delta(&cover_delta)
                .expect("upload 128x128 cover");
            let mut cover_desc = D3D11_TEXTURE2D_DESC::default();
            renderer.textures[&cover_id]
                .texture
                .GetDesc(&mut cover_desc);
            assert_eq!(cover_desc.MipLevels, 2);
            assert_eq!(cover_desc.Usage, D3D11_USAGE_IMMUTABLE);
            assert_eq!(cover_desc.BindFlags, D3D11_BIND_SHADER_RESOURCE.0 as u32);
            assert_eq!(cover_desc.MiscFlags, 0);

            // 4. set_hidden(true) drops RTs/RTV and shrinks swapchain to 1x1 keeping BufferCount=3 + FLIP_DISCARD.
            renderer.set_hidden(true);
            assert!(renderer.glass_pyramid.is_none());
            assert!(renderer.kawarp_rt.is_none());
            assert!(renderer.rtv.is_none());
            assert!(renderer.back_buffer.is_none());
            assert!(renderer.swapchain_shrunk);
            let sc_hidden = renderer.swap_chain.GetDesc1().expect("hidden sc desc");
            assert_eq!((sc_hidden.Width, sc_hidden.Height), (1, 1));
            assert_eq!(sc_hidden.BufferCount, SWAPCHAIN_BUFFER_COUNT);
            assert_eq!(sc_hidden.SwapEffect, DXGI_SWAP_EFFECT_FLIP_DISCARD);

            // 5. set_hidden(false) immediately restores swapchain to 1920x1080 and recreates RTV.
            renderer.set_hidden(false);
            assert!(!renderer.swapchain_shrunk);
            assert!(renderer.rtv.is_some());
            assert!(renderer.back_buffer.is_some());
            let sc_restored = renderer.swap_chain.GetDesc1().expect("restored sc desc");
            assert_eq!((sc_restored.Width, sc_restored.Height), (1920, 1080));
            assert_eq!(sc_restored.BufferCount, SWAPCHAIN_BUFFER_COUNT);
            assert_eq!(sc_restored.SwapEffect, DXGI_SWAP_EFFECT_FLIP_DISCARD);

            drop(renderer);
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn icon_atlas_partial_update_subresource_preserves_existing_pixels_on_default_srv_texture() {
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_USAGE_STAGING,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("bong_d3d11_icon_atlas_partial_test"),
                WS_POPUP,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .expect("hidden test HWND");
            let mut renderer =
                D3d11Renderer::new(hwnd.0 as isize, 320, 240).expect("D3D11 renderer");

            let read_pixel = |renderer: &D3d11Renderer, id: egui::TextureId, px: usize, py: usize| {
                let tex = &renderer.textures[&id].texture;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                tex.GetDesc(&mut desc);
                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                    MipLevels: 1,
                    ..desc
                };
                let mut staging: Option<ID3D11Texture2D> = None;
                renderer
                    .device
                    .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                    .expect("staging texture");
                let staging = staging.expect("staging instance");
                renderer
                    .context
                    .CopySubresourceRegion(&staging, 0, 0, 0, 0, tex, 0, None);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                renderer
                    .context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .expect("map staging");
                let row_ptr = (mapped.pData as *const u8).add(py * mapped.RowPitch as usize);
                let off = px * 4;
                let rgba = [*row_ptr.add(off), *row_ptr.add(off + 1), *row_ptr.add(off + 2), *row_ptr.add(off + 3)];
                renderer.context.Unmap(&staging, 0);
                rgba
            };

            // 1. Font texture and 1-mip Color texture use D3D11_USAGE_DEFAULT + SRV-only.
            let font_id = egui::TextureId::Managed(0);
            let mut font_img = egui::FontImage::new([64, 64]);
            font_img.pixels.fill(1.0);
            let mut font_delta = egui::TexturesDelta::default();
            font_delta.set.push((
                font_id,
                egui::epaint::ImageDelta::full(font_img, egui::TextureOptions::LINEAR),
            ));
            renderer
                .apply_textures_delta(&font_delta)
                .expect("upload font");
            let mut font_desc = D3D11_TEXTURE2D_DESC::default();
            renderer.textures[&font_id].texture.GetDesc(&mut font_desc);
            assert_eq!(font_desc.Usage, D3D11_USAGE_DEFAULT);
            assert_eq!(font_desc.MipLevels, 1);
            assert_eq!(font_desc.BindFlags, D3D11_BIND_SHADER_RESOURCE.0 as u32);
            assert_eq!(font_desc.MiscFlags, 0);

            // 2. IconAtlas uploads full 256x256 with icon #1 at [1, 1], then lazily set_partial icon #2 at [30, 1] and #3 at [60, 1].
            let atlas_id = egui::TextureId::Managed(7);
            let mut full_atlas = egui::ColorImage::new([256, 256], egui::Color32::TRANSPARENT);
            for y in 1..27 {
                for x in 1..27 {
                    full_atlas.pixels[y * 256 + x] =
                        egui::Color32::from_rgba_premultiplied(240, 80, 40, 255);
                }
            }
            let mut d1 = egui::TexturesDelta::default();
            d1.set.push((
                atlas_id,
                egui::epaint::ImageDelta::full(full_atlas, egui::TextureOptions::LINEAR),
            ));
            renderer.apply_textures_delta(&d1).expect("upload initial atlas");

            let patch2 = egui::ColorImage::new(
                [26, 26],
                egui::Color32::from_rgba_premultiplied(40, 200, 120, 255),
            );
            let mut d2 = egui::TexturesDelta::default();
            d2.set.push((
                atlas_id,
                egui::epaint::ImageDelta::partial([30, 1], patch2, egui::TextureOptions::LINEAR),
            ));
            renderer
                .apply_textures_delta(&d2)
                .expect("first partial update promotes to DEFAULT and preserves icon #1");

            let mut atlas_desc = D3D11_TEXTURE2D_DESC::default();
            renderer.textures[&atlas_id].texture.GetDesc(&mut atlas_desc);
            assert_eq!((atlas_desc.Width, atlas_desc.Height), (256, 256));
            assert_eq!(atlas_desc.Usage, D3D11_USAGE_DEFAULT);
            assert_eq!(atlas_desc.MipLevels, 1);
            assert_eq!(atlas_desc.BindFlags, D3D11_BIND_SHADER_RESOURCE.0 as u32);
            assert_eq!(atlas_desc.MiscFlags, 0);

            let patch3 = egui::ColorImage::new(
                [26, 26],
                egui::Color32::from_rgba_premultiplied(80, 140, 250, 255),
            );
            let mut d3 = egui::TexturesDelta::default();
            d3.set.push((
                atlas_id,
                egui::epaint::ImageDelta::partial([60, 1], patch3, egui::TextureOptions::LINEAR),
            ));
            renderer
                .apply_textures_delta(&d3)
                .expect("second partial update via UpdateSubresource");

            assert_eq!(read_pixel(&renderer, atlas_id, 10, 10), [240, 80, 40, 255]);
            assert_eq!(read_pixel(&renderer, atlas_id, 40, 10), [40, 200, 120, 255]);
            assert_eq!(read_pixel(&renderer, atlas_id, 70, 10), [80, 140, 250, 255]);

            drop(renderer);
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn scroll_blur_cache_throttles_during_scroll_and_refreshes_on_settle_or_panel_change() {
        let t0 = Instant::now();
        assert_eq!(GLASS_SCROLL_BLUR_INTERVAL, Duration::from_millis(42));

        // During active scroll with changed backdrop and valid non-overlapping cache: throttled until >= 42 ms (~24 FPS).
        assert!(!glass_blur_needs_refresh(
            true,
            true,
            true,
            false,
            false,
            Some(t0),
            t0 + Duration::from_millis(7),
        ));
        assert!(!glass_blur_needs_refresh(
            true,
            true,
            true,
            false,
            false,
            Some(t0),
            t0 + Duration::from_millis(41),
        ));
        assert!(glass_blur_needs_refresh(
            true,
            true,
            true,
            false,
            false,
            Some(t0),
            t0 + GLASS_SCROLL_BLUR_INTERVAL,
        ));

        // Unchanged backdrop (e.g., 30 FPS EQ above Player Bar or seekbar tick on top of Player Bar):
        // cache hits cleanly with zero Dual Kawase pyramid passes even when NOT scrolling!
        assert!(!glass_blur_needs_refresh(
            false,
            true,
            true,
            true,
            false,
            Some(t0),
            t0 + Duration::from_secs(5),
        ));

        // Scroll settles with changed backdrop, cache invalidated (resize), or panel rects/overlap changed -> immediate refresh.
        assert!(glass_blur_needs_refresh(
            false,
            true,
            true,
            false,
            false,
            Some(t0),
            t0 + Duration::from_millis(1),
        ));
        assert!(glass_blur_needs_refresh(
            true,
            false,
            true,
            true,
            false,
            Some(t0),
            t0 + Duration::from_millis(1),
        ));
        assert!(glass_blur_needs_refresh(
            true,
            true,
            false,
            true,
            false,
            Some(t0),
            t0 + Duration::from_millis(1),
        ));
        assert!(glass_blur_needs_refresh(
            true,
            true,
            true,
            true,
            true,
            Some(t0),
            t0 + Duration::from_millis(1),
        ));

        // Backdrop hash ignores draws outside the frosted bar's padded source box (e.g. Queue Drawer EQ)
        // and detects any draw/color/texture change inside the frosted bar's source box.
        let bar_rect = egui::Rect::from_min_max(egui::pos2(16.0, 662.0), egui::pos2(1264.0, 752.0));
        let full_scissor = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 760,
        };
        let bar_plan = compute_kawase_plan(bar_rect, full_scissor, 16.0, 1.0, 1.0, [1280, 760], false)
            .expect("bar plan");
        let bar_sig = GlassOpSignature::from_plan(&bar_plan, false);
        let quad = |x0: f32, y0: f32, x1: f32, y1: f32, col: [u8; 4]| -> Vec<GpuVertex> {
            vec![
                GpuVertex { pos: [x0, y0], uv: [0.0, 0.0], color: col },
                GpuVertex { pos: [x1, y0], uv: [1.0, 0.0], color: col },
                GpuVertex { pos: [x1, y1], uv: [1.0, 1.0], color: col },
                GpuVertex { pos: [x0, y1], uv: [0.0, 1.0], color: col },
            ]
        };
        // Quad 0: static card behind Player Bar; Quad 1: animated 3-bar EQ well above Player Bar.
        let mut verts_a = quad(100.0, 680.0, 260.0, 740.0, [40, 40, 40, 255]);
        verts_a.extend(quad(1020.0, 180.0, 1040.0, 200.0, [255, 255, 255, 255]));
        let mut verts_b = quad(100.0, 680.0, 260.0, 740.0, [40, 40, 40, 255]);
        verts_b.extend(quad(1020.0, 186.0, 1040.0, 200.0, [255, 255, 255, 255]));
        let mut verts_behind_moved = quad(100.0, 672.0, 260.0, 732.0, [40, 40, 40, 255]);
        verts_behind_moved.extend(quad(1020.0, 186.0, 1040.0, 200.0, [255, 255, 255, 255]));
        let indices = vec![0u32, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        let ops = vec![RenderOp::Draw(DrawCall {
            base_vertex: 0,
            index_start: 0,
            index_count: 12,
            texture_id: egui::TextureId::Managed(1),
            scissor: full_scissor,
        })];
        let h_a = compute_glass_backdrop_hash(
            [0.01, 0.01, 0.01, 1.0],
            [1280, 760],
            1.0,
            bar_sig,
            bar_plan,
            &ops,
            &verts_a,
            &indices,
            |_| 1,
        );
        let h_b = compute_glass_backdrop_hash(
            [0.01, 0.01, 0.01, 1.0],
            [1280, 760],
            1.0,
            bar_sig,
            bar_plan,
            &ops,
            &verts_b,
            &indices,
            |_| 1,
        );
        let h_moved = compute_glass_backdrop_hash(
            [0.01, 0.01, 0.01, 1.0],
            [1280, 760],
            1.0,
            bar_sig,
            bar_plan,
            &ops,
            &verts_behind_moved,
            &indices,
            |_| 1,
        );
        let h_tex_changed = compute_glass_backdrop_hash(
            [0.01, 0.01, 0.01, 1.0],
            [1280, 760],
            1.0,
            bar_sig,
            bar_plan,
            &ops,
            &verts_a,
            &indices,
            |_| 2,
        );
        assert_eq!(
            h_a, h_b,
            "animating EQ bars above the floating Player Bar must not invalidate cached frost blur"
        );
        assert_ne!(
            h_a, h_moved,
            "moving content behind the floating Player Bar must invalidate cached frost blur"
        );
        assert_ne!(
            h_a, h_tex_changed,
            "updating a texture drawn behind the floating Player Bar must invalidate cached frost blur"
        );

        // Kawarp runs continuously at its smooth KAWARP_REDRAW_INTERVAL cadence (~18 FPS)
        // with no scroll pause or settle jump, while structural/transition changes redraw immediately.
        let base = KawarpCacheState {
            tex_a: egui::TextureId::Managed(1),
            tex_b: egui::TextureId::Managed(2),
            pass_w: 480,
            pass_h: 270,
            blend: 1.0,
            intensity: 0.45,
            saturation: 1.3,
            dim: 0.72,
            contrast: 1.05,
            rotate: 0.1,
            alpha: 1.0,
            time: 10.0,
            scale: 1.0,
        };
        let mut moved = base;
        moved.time += 0.02;
        assert!(!kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &moved,
            t0 + Duration::from_millis(10),
        ));
        assert!(kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &moved,
            t0 + KAWARP_REDRAW_INTERVAL,
        ));

        let mut fading = base;
        fading.blend = 0.5;
        assert!(kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &fading,
            t0 + Duration::from_millis(7),
        ));
        let mut resized = base;
        resized.pass_w = 320;
        assert!(kawarp_needs_redraw(
            Some(t0),
            Some(&base),
            &resized,
            t0 + Duration::from_millis(1),
        ));
    }

    #[test]
    fn device_lost_hr_classification_matches_removed_and_reset() {
        assert!(is_device_lost_hr(DXGI_ERROR_DEVICE_REMOVED));
        assert!(is_device_lost_hr(DXGI_ERROR_DEVICE_RESET));
        assert!(!is_device_lost_hr(DXGI_STATUS_OCCLUDED));
        assert!(!is_device_lost_hr(S_OK));
        assert!(D3d11Error::DeviceLost(DXGI_ERROR_DEVICE_REMOVED).is_device_lost());
        assert!(!D3d11Error::EmptySwapChain.is_device_lost());
    }

    #[test]
    fn eviction_trim_gate_requires_4mb_5s_cooldown_and_not_scrolling() {
        let t0 = Instant::now();
        assert_eq!(texture_byte_size(160, 160, 2), 160 * 160 * 4 + 80 * 80 * 4);
        assert_eq!(texture_byte_size(160, 160, 1), 160 * 160 * 4);

        assert!(!should_eviction_trim(EVICTION_TRIM_BYTES - 1, None, t0, false));
        assert!(!should_eviction_trim(EVICTION_TRIM_BYTES, None, t0, true));
        assert!(should_eviction_trim(EVICTION_TRIM_BYTES, None, t0, false));
        assert!(!should_eviction_trim(
            EVICTION_TRIM_BYTES,
            Some(t0),
            t0 + Duration::from_secs(4),
            false
        ));
        assert!(should_eviction_trim(
            EVICTION_TRIM_BYTES,
            Some(t0),
            t0 + EVICTION_TRIM_COOLDOWN,
            false
        ));
    }
}
