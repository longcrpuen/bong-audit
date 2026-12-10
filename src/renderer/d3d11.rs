use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::copy_nonoverlapping;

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
    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_MINIMUM_POWER, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIAdapter1,
    IDXGIDevice3, IDXGIFactory2, IDXGIFactory6, IDXGISwapChain1,
};
use windows::core::{Interface, PCSTR};

use crate::ui::classic::preset::FrostedGlassRequest;

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for egui D3D11 quad rendering.
// Source HLSL: ScreenSize cbuffer(b0), VsIn(POSITION, TEXCOORD0, COLOR0) -> NDC,
// PsIn -> tex0.Sample(samp0, uv) * color.
const VS_DXBC: &[u8] = include_bytes!("shaders/vs.cso");
const PS_DXBC: &[u8] = include_bytes!("shaders/ps.cso");

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for lightweight separable frosted glass:
// - glass_vs: fullscreen triangle via SV_VertexID.
// - glass_blur_ps: 5-tap bilinear separable Gaussian blur clamped to [uv_min, uv_max].
// - glass_composite_ps: rounded-rect SDF mask + saturate + contrast + premultiplied alpha.
const GLASS_VS_DXBC: &[u8] = include_bytes!("shaders/glass_vs.cso");
const GLASS_BLUR_PS_DXBC: &[u8] = include_bytes!("shaders/glass_blur_ps.cso");
const GLASS_COMPOSITE_PS_DXBC: &[u8] = include_bytes!("shaders/glass_composite_ps.cso");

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
struct BlurConstants {
    texel_step: [f32; 2],
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GlassCompositeConstants {
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    rect_size: [f32; 2],
    radius: f32,
    saturate_k: f32,
    contrast_k: f32,
    opacity: f32,
    _pad: [f32; 2],
}

struct GlassTargets {
    crop_w: u32,
    crop_h: u32,
    blur_w: u32,
    blur_h: u32,
    scene_crop: ID3D11Texture2D,
    scene_crop_srv: ID3D11ShaderResourceView,
    blur_a_rtv: ID3D11RenderTargetView,
    blur_a_srv: ID3D11ShaderResourceView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GlassCacheKey {
    slot: usize,
    gx0: u32,
    gy0: u32,
    gx1: u32,
    gy1: u32,
    blur_bits: u32,
    sat_bits: u32,
    con_bits: u32,
    scene_generation: u64,
}

struct CachedGlassSlot {
    key: Option<GlassCacheKey>,
    tex_w: u32,
    tex_h: u32,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    _tex: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

fn glass_blur_dims(sw: u32, sh: u32) -> (u32, u32) {
    ((sw / 4).max(1), (sh / 4).max(1))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlassSubrect {
    pub gx0: u32,
    pub gy0: u32,
    pub gx1: u32,
    pub gy1: u32,
    pub gw: u32,
    pub gh: u32,
    pub sx0: u32,
    pub sy0: u32,
    pub sx1: u32,
    pub sy1: u32,
    pub sw: u32,
    pub sh: u32,
    pub bw: u32,
    pub bh: u32,
}

pub(crate) fn compute_glass_subrect(
    rect: egui::Rect,
    blur_px: f32,
    ppp: f32,
    screen_w: u32,
    screen_h: u32,
) -> Option<GlassSubrect> {
    if screen_w == 0 || screen_h == 0 || !rect.is_finite() {
        return None;
    }
    let gx0 = (rect.min.x * ppp).floor().clamp(0.0, screen_w as f32) as u32;
    let gy0 = (rect.min.y * ppp).floor().clamp(0.0, screen_h as f32) as u32;
    let gx1 = (rect.max.x * ppp).ceil().clamp(0.0, screen_w as f32) as u32;
    let gy1 = (rect.max.y * ppp).ceil().clamp(0.0, screen_h as f32) as u32;
    if gx1 <= gx0 || gy1 <= gy0 {
        return None;
    }
    let gw = gx1 - gx0;
    let gh = gy1 - gy0;
    let pad = (blur_px.max(0.0) * ppp.max(0.1) * 1.5)
        .ceil()
        .clamp(8.0, 48.0) as u32;
    let sx0 = gx0.saturating_sub(pad);
    let sy0 = gy0.saturating_sub(pad);
    let sx1 = (gx1 + pad).min(screen_w);
    let sy1 = (gy1 + pad).min(screen_h);
    let sw = sx1 - sx0;
    let sh = sy1 - sy0;
    let (bw, bh) = glass_blur_dims(sw, sh);
    Some(GlassSubrect {
        gx0,
        gy0,
        gx1,
        gy1,
        gw,
        gh,
        sx0,
        sy0,
        sx1,
        sy1,
        sw,
        sh,
        bw,
        bh,
    })
}

struct D3d11Texture {
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    width: u32,
    height: u32,
    nearest: bool,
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
    Glass {
        req: FrostedGlassRequest,
        scissor: RECT,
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
    width: u32,
    height: u32,
    adapter_name: String,
    adapter_vendor_id: u32,
    adapter_device_id: u32,

    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    glass_vs: ID3D11VertexShader,
    glass_blur_ps: ID3D11PixelShader,
    glass_composite_ps: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    constant_buffer: ID3D11Buffer,
    blur_cb: ID3D11Buffer,
    comp_cb: ID3D11Buffer,
    blend_state: ID3D11BlendState,
    opaque_blend_state: ID3D11BlendState,
    rasterizer_state: ID3D11RasterizerState,
    no_scissor_rast: ID3D11RasterizerState,
    linear_sampler: ID3D11SamplerState,
    nearest_sampler: ID3D11SamplerState,
    glass_targets: Option<GlassTargets>,
    glass_cache: Vec<CachedGlassSlot>,

    vertex_buffer: Option<ID3D11Buffer>,
    vertex_capacity: usize,
    index_buffer: Option<ID3D11Buffer>,
    index_capacity: usize,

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

            // Select strictly the single lowest-power adapter (never enumerate all adapters!).
            let adapter: IDXGIAdapter1 = match factory2.cast::<IDXGIFactory6>() {
                Ok(factory6) => {
                    factory6.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)?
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
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };

            let swap_chain = factory2.CreateSwapChainForHwnd(&device, hwnd, &sc_desc, None, None)?;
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

            let mut glass_blur_ps: Option<ID3D11PixelShader> = None;
            device.CreatePixelShader(GLASS_BLUR_PS_DXBC, None, Some(&mut glass_blur_ps))?;
            let glass_blur_ps = glass_blur_ps.ok_or(D3d11Error::EmptySwapChain)?;

            let mut glass_composite_ps: Option<ID3D11PixelShader> = None;
            device.CreatePixelShader(GLASS_COMPOSITE_PS_DXBC, None, Some(&mut glass_composite_ps))?;
            let glass_composite_ps = glass_composite_ps.ok_or(D3d11Error::EmptySwapChain)?;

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
            let blur_cb = create_dynamic_cb(&device, size_of::<BlurConstants>() as u32)?;
            let comp_cb = create_dynamic_cb(&device, size_of::<GlassCompositeConstants>() as u32)?;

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
                width: init_w,
                height: init_h,
                adapter_name,
                adapter_vendor_id: desc.VendorId,
                adapter_device_id: desc.DeviceId,
                vs,
                ps,
                glass_vs,
                glass_blur_ps,
                glass_composite_ps,
                input_layout,
                constant_buffer,
                blur_cb,
                comp_cb,
                blend_state,
                opaque_blend_state,
                rasterizer_state,
                no_scissor_rast,
                linear_sampler,
                nearest_sampler,
                glass_targets: None,
                glass_cache: Vec::new(),
                vertex_buffer: None,
                vertex_capacity: 0,
                index_buffer: None,
                index_capacity: 0,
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

        // SAFETY: RTV and back_buffer are unbound and dropped before SwapChain ResizeBuffers.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            self.rtv = None;
            self.back_buffer = None;
            self.glass_targets = None;
            self.glass_cache.clear();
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

    pub fn render(
        &mut self,
        clear_rgba: [f32; 4],
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures_delta: &egui::TexturesDelta,
        scene_generation: u64,
    ) -> Result<(), D3d11Error> {
        if !textures_delta.set.is_empty() {
            for (id, delta) in &textures_delta.set {
                self.upload_texture(*id, delta)?;
            }
            self.scratch_rgba.clear();
            self.scratch_rgba.shrink_to(64 * 1024);
        }
        let effective_gen = scene_generation;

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

        let Some(rtv) = self.rtv.clone() else {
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
                    if let Some(req) = cb.callback.downcast_ref::<FrostedGlassRequest>() {
                        self.scratch_ops.push(RenderOp::Glass {
                            req: *req,
                            scissor,
                        });
                    }
                }
            }
        }

        // SAFETY: All D3D11 resources belong to `self.device` on this single UI thread.
        unsafe {
            let rtv_slice = [Some(rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            self.context.ClearRenderTargetView(&rtv, &clear_rgba);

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

                self.bind_egui_pipeline(&rtv, &full_viewport);

                let mut glass_slot = 0usize;
                for idx in 0..self.scratch_ops.len() {
                    match self.scratch_ops[idx] {
                        RenderOp::Draw(ref draw) => {
                            let Some(tex) = self.textures.get(&draw.texture_id) else {
                                continue;
                            };
                            self.context.RSSetScissorRects(Some(&[draw.scissor]));
                            let srv_opt = [Some(tex.srv.clone())];
                            self.context.PSSetShaderResources(0, Some(&srv_opt));
                            let samp = if tex.nearest {
                                self.nearest_sampler.clone()
                            } else {
                                self.linear_sampler.clone()
                            };
                            self.context.PSSetSamplers(0, Some(&[Some(samp)]));
                            self.context
                                .DrawIndexed(draw.index_count, draw.index_start, draw.base_vertex);
                        }
                        RenderOp::Glass { req, scissor } => {
                            self.render_frosted_glass(
                                &rtv,
                                req,
                                scissor,
                                ppp,
                                glass_slot,
                                effective_gen,
                            )?;
                            glass_slot += 1;
                            self.bind_egui_pipeline(&rtv, &full_viewport);
                        }
                    }
                }
            }

            let present_hr = self.swap_chain.Present(1, DXGI_PRESENT(0));
            if present_hr.is_err() && present_hr != DXGI_STATUS_OCCLUDED {
                present_hr.ok()?;
            }
        }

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

    fn ensure_glass_targets(&mut self, sw: u32, sh: u32) -> Result<(), D3d11Error> {
        let (bw, bh) = glass_blur_dims(sw, sh);
        let need_alloc = match self.glass_targets {
            Some(ref t) => sw > t.crop_w || sh > t.crop_h || bw > t.blur_w || bh > t.blur_h,
            None => true,
        };
        if need_alloc {
            let new_cw = self.glass_targets.as_ref().map_or(sw, |t| t.crop_w.max(sw));
            let new_ch = self.glass_targets.as_ref().map_or(sh, |t| t.crop_h.max(sh));
            let (new_bw, new_bh) = glass_blur_dims(new_cw, new_ch);
            // SAFETY: Creates standard UNORM render-target / SRV textures on `self.device`.
            unsafe {
                let (scene_crop, _, scene_crop_srv) = create_glass_tex(
                    &self.device,
                    new_cw,
                    new_ch,
                    false,
                )?;
                let (_blur_a, blur_a_rtv, blur_a_srv) = create_glass_tex(
                    &self.device,
                    new_bw,
                    new_bh,
                    true,
                )?;
                self.glass_targets = Some(GlassTargets {
                    crop_w: new_cw,
                    crop_h: new_ch,
                    blur_w: new_bw,
                    blur_h: new_bh,
                    scene_crop,
                    scene_crop_srv,
                    blur_a_rtv: blur_a_rtv.ok_or(D3d11Error::EmptySwapChain)?,
                    blur_a_srv,
                });
            }
        }
        Ok(())
    }

    fn ensure_glass_cache_slot(
        &mut self,
        slot_idx: usize,
        bw: u32,
        bh: u32,
    ) -> Result<(), D3d11Error> {
        while self.glass_cache.len() <= slot_idx {
            let (tex, rtv, srv) = unsafe { create_glass_tex(&self.device, bw, bh, true)? };
            self.glass_cache.push(CachedGlassSlot {
                key: None,
                tex_w: bw,
                tex_h: bh,
                uv_min: [0.0, 0.0],
                uv_max: [1.0, 1.0],
                _tex: tex,
                rtv: rtv.ok_or(D3d11Error::EmptySwapChain)?,
                srv,
            });
        }
        let slot = &mut self.glass_cache[slot_idx];
        if bw > slot.tex_w || bh > slot.tex_h {
            let new_w = slot.tex_w.max(bw);
            let new_h = slot.tex_h.max(bh);
            let (tex, rtv, srv) = unsafe { create_glass_tex(&self.device, new_w, new_h, true)? };
            *slot = CachedGlassSlot {
                key: None,
                tex_w: new_w,
                tex_h: new_h,
                uv_min: [0.0, 0.0],
                uv_max: [1.0, 1.0],
                _tex: tex,
                rtv: rtv.ok_or(D3d11Error::EmptySwapChain)?,
                srv,
            };
        }
        Ok(())
    }

    unsafe fn run_blur_pass(
        &self,
        srv: &ID3D11ShaderResourceView,
        dst_rtv: &ID3D11RenderTargetView,
        vp_w: u32,
        vp_h: u32,
        cb: &BlurConstants,
    ) -> Result<(), D3d11Error> {
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.blur_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            copy_nonoverlapping(cb, mapped.pData.cast::<BlurConstants>(), 1);
            self.context.Unmap(&self.blur_cb, 0);

            self.context.PSSetShaderResources(0, Some(&[None]));
            let rtv_slice = [Some(dst_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: vp_w as f32,
                Height: vp_h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[vp]));
            let cb_opt = [Some(self.blur_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&cb_opt));
            let srv_opt = [Some(srv.clone())];
            self.context.PSSetShaderResources(0, Some(&srv_opt));
            self.context.Draw(3, 0);
        }
        Ok(())
    }

    unsafe fn render_frosted_glass(
        &mut self,
        main_rtv: &ID3D11RenderTargetView,
        req: FrostedGlassRequest,
        scissor: RECT,
        ppp: f32,
        slot_idx: usize,
        scene_generation: u64,
    ) -> Result<(), D3d11Error> {
        let Some(back_buffer) = self.back_buffer.clone() else {
            return Ok(());
        };
        let Some(sub) = compute_glass_subrect(req.rect, req.blur_px, ppp, self.width, self.height) else {
            return Ok(());
        };
        let GlassSubrect {
            gx0,
            gy0,
            gx1,
            gy1,
            gw,
            gh,
            sx0,
            sy0,
            sx1,
            sy1,
            sw,
            sh,
            bw,
            bh,
        } = sub;

        let key = GlassCacheKey {
            slot: slot_idx,
            gx0,
            gy0,
            gx1,
            gy1,
            blur_bits: req.blur_px.to_bits(),
            sat_bits: req.saturate.to_bits(),
            con_bits: req.contrast.to_bits(),
            scene_generation,
        };
        let cache_hit = self
            .glass_cache
            .get(slot_idx)
            .is_some_and(|s| s.key == Some(key));

        unsafe {
            self.context.IASetInputLayout(None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.glass_vs, None);
            self.context
                .PSSetSamplers(0, Some(&[Some(self.linear_sampler.clone())]));

            if !cache_hit {
                self.ensure_glass_targets(sw, sh)?;
                self.ensure_glass_cache_slot(slot_idx, bw, bh)?;
                let Some(ref targets) = self.glass_targets else {
                    return Ok(());
                };
                let crop_w_f = targets.crop_w as f32;
                let crop_h_f = targets.crop_h as f32;
                let blur_w_f = targets.blur_w as f32;
                let blur_h_f = targets.blur_h as f32;

                self.context.OMSetRenderTargets(None, None);
                self.context.PSSetShaderResources(0, Some(&[None]));

                let src_box = D3D11_BOX {
                    left: sx0,
                    top: sy0,
                    front: 0,
                    right: sx1,
                    bottom: sy1,
                    back: 1,
                };
                self.context.CopySubresourceRegion(
                    &targets.scene_crop,
                    0,
                    0,
                    0,
                    0,
                    &back_buffer,
                    0,
                    Some(&src_box),
                );

                self.context.PSSetShader(&self.glass_blur_ps, None);
                self.context
                    .OMSetBlendState(&self.opaque_blend_state, None, u32::MAX);
                self.context.RSSetState(&self.no_scissor_rast);

                let crop_uv_min = [0.5 / crop_w_f, 0.5 / crop_h_f];
                let crop_uv_max = [
                    (sw as f32 - 0.5).max(0.5) / crop_w_f,
                    (sh as f32 - 0.5).max(0.5) / crop_h_f,
                ];
                let blur_uv_min = [0.5 / blur_w_f, 0.5 / blur_h_f];
                let blur_uv_max = [
                    (bw as f32 - 0.5).max(0.5) / blur_w_f,
                    (bh as f32 - 0.5).max(0.5) / blur_h_f,
                ];
                let sigma_scale = (req.blur_px * ppp / 4.0).clamp(0.8, 3.0);

                self.run_blur_pass(
                    &targets.scene_crop_srv,
                    &targets.blur_a_rtv,
                    bw,
                    bh,
                    &BlurConstants {
                        texel_step: [sigma_scale / crop_w_f, 0.0],
                        uv_min: crop_uv_min,
                        uv_max: crop_uv_max,
                        _pad: [0.0, 0.0],
                    },
                )?;
                let slot_rtv = self.glass_cache[slot_idx].rtv.clone();
                self.run_blur_pass(
                    &targets.blur_a_srv,
                    &slot_rtv,
                    bw,
                    bh,
                    &BlurConstants {
                        texel_step: [0.0, sigma_scale / blur_h_f],
                        uv_min: blur_uv_min,
                        uv_max: blur_uv_max,
                        _pad: [0.0, 0.0],
                    },
                )?;

                let slot = &mut self.glass_cache[slot_idx];
                let slot_w_f = slot.tex_w as f32;
                let slot_h_f = slot.tex_h as f32;
                let s_uv_min = [0.5 / slot_w_f, 0.5 / slot_h_f];
                let s_uv_max = [
                    (bw as f32 - 0.5).max(0.5) / slot_w_f,
                    (bh as f32 - 0.5).max(0.5) / slot_h_f,
                ];
                let u0 = (gx0 - sx0) as f32 / sw as f32;
                let u1 = (gx1 - sx0) as f32 / sw as f32;
                let v0 = (gy0 - sy0) as f32 / sh as f32;
                let v1 = (gy1 - sy0) as f32 / sh as f32;
                let valid_u = bw as f32 / slot_w_f;
                let valid_v = bh as f32 / slot_h_f;
                slot.uv_min = [
                    (u0 * valid_u).clamp(s_uv_min[0], s_uv_max[0]),
                    (v0 * valid_v).clamp(s_uv_min[1], s_uv_max[1]),
                ];
                slot.uv_max = [
                    (u1 * valid_u).clamp(s_uv_min[0], s_uv_max[0]),
                    (v1 * valid_v).clamp(s_uv_min[1], s_uv_max[1]),
                ];
                slot.key = Some(key);
            }

            let slot = &self.glass_cache[slot_idx];
            let comp = GlassCompositeConstants {
                uv_min: slot.uv_min,
                uv_max: slot.uv_max,
                rect_size: [gw as f32, gh as f32],
                radius: req.corner_radius * ppp,
                saturate_k: req.saturate,
                contrast_k: req.contrast,
                opacity: req.opacity,
                _pad: [0.0, 0.0],
            };
            let mut mapped_comp = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(
                &self.comp_cb,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped_comp),
            )?;
            copy_nonoverlapping(&comp, mapped_comp.pData.cast::<GlassCompositeConstants>(), 1);
            self.context.Unmap(&self.comp_cb, 0);

            self.context.PSSetShaderResources(0, Some(&[None]));
            let rtv_slice = [Some(main_rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            let glass_vp = D3D11_VIEWPORT {
                TopLeftX: gx0 as f32,
                TopLeftY: gy0 as f32,
                Width: gw as f32,
                Height: gh as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[glass_vp]));
            self.context.RSSetState(&self.rasterizer_state);
            self.context.RSSetScissorRects(Some(&[scissor]));
            self.context
                .OMSetBlendState(&self.blend_state, None, u32::MAX);
            self.context.PSSetShader(&self.glass_composite_ps, None);
            let cb_opt = [Some(self.comp_cb.clone())];
            self.context.PSSetConstantBuffers(0, Some(&cb_opt));
            let srv_opt = [Some(slot.srv.clone())];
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
        self.glass_cache.clear();
        self.glass_targets = None;
        self.rtv = None;
        self.back_buffer = None;
        self.vertex_buffer = None;
        self.index_buffer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_blur_uses_quarter_res_and_cache_key_tracks_scene_generation() {
        assert_eq!(glass_blur_dims(1280, 120), (320, 30));
        assert_eq!(glass_blur_dims(3, 2), (1, 1));

        let k1 = GlassCacheKey {
            slot: 0,
            gx0: 10,
            gy0: 20,
            gx1: 410,
            gy1: 110,
            blur_bits: 16.0_f32.to_bits(),
            sat_bits: 1.5_f32.to_bits(),
            con_bits: 1.0_f32.to_bits(),
            scene_generation: 7,
        };
        let mut k2 = k1;
        assert_eq!(k1, k2);
        k2.scene_generation = 8;
        assert_ne!(k1, k2);
    }

    #[test]
    fn compute_glass_subrect_clamps_panel_rect_and_halo_to_screen_bounds() {
        let sub = compute_glass_subrect(
            egui::Rect::from_min_max(egui::pos2(16.0, 982.0), egui::pos2(1904.0, 1072.0)),
            16.0,
            1.0,
            1920,
            1080,
        )
        .expect("valid panel rect");
        assert_eq!((sub.gx0, sub.gy0, sub.gx1, sub.gy1), (16, 982, 1904, 1072));
        assert_eq!((sub.sx0, sub.sy0, sub.sx1, sub.sy1), (0, 958, 1920, 1080));
        assert!(sub.sw * sub.sh < (1920 * 1080) / 5);
        assert_eq!((sub.bw, sub.bh), (1920 / 4, 122 / 4));

        let clipped = compute_glass_subrect(
            egui::Rect::from_min_max(egui::pos2(-50.0, -20.0), egui::pos2(200.0, 40.0)),
            10.0,
            1.25,
            1280,
            720,
        )
        .expect("clipped rect");
        assert_eq!(clipped.gx0, 0);
        assert_eq!(clipped.gy0, 0);
        assert_eq!(clipped.sx0, 0);
        assert_eq!(clipped.sy0, 0);
        assert_eq!(clipped.gx1, 250);
        assert_eq!(clipped.gy1, 50);

        assert_eq!(
            compute_glass_subrect(
                egui::Rect::from_min_max(egui::pos2(1300.0, 10.0), egui::pos2(1400.0, 60.0)),
                10.0,
                1.0,
                1280,
                720,
            ),
            None
        );
        assert_eq!(
            compute_glass_subrect(
                egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(10.0, 50.0)),
                10.0,
                1.0,
                1280,
                720,
            ),
            None
        );
    }
}
