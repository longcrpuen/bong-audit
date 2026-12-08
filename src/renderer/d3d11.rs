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
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_SHADER_RESOURCE,
    D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE,
    D3D11_BLEND_OP_ADD, D3D11_BOX, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL,
    D3D11_COMPARISON_ALWAYS, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_SINGLETHREADED,
    D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_VERTEX_DATA,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0,
    D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
    D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
    ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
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

// Precompiled DXBC bytecode (`vs_4_0` / `ps_4_0`) for egui D3D11 quad rendering.
// Source HLSL: ScreenSize cbuffer(b0), VsIn(POSITION, TEXCOORD0, COLOR0) -> NDC,
// PsIn -> tex0.Sample(samp0, uv) * color.
const VS_DXBC: &[u8] = include_bytes!("shaders/vs.cso");
const PS_DXBC: &[u8] = include_bytes!("shaders/ps.cso");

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
    rtv: Option<ID3D11RenderTargetView>,
    width: u32,
    height: u32,
    adapter_name: String,
    adapter_vendor_id: u32,
    adapter_device_id: u32,

    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    constant_buffer: ID3D11Buffer,
    blend_state: ID3D11BlendState,
    rasterizer_state: ID3D11RasterizerState,
    linear_sampler: ID3D11SamplerState,
    nearest_sampler: ID3D11SamplerState,

    vertex_buffer: Option<ID3D11Buffer>,
    vertex_capacity: usize,
    index_buffer: Option<ID3D11Buffer>,
    index_capacity: usize,

    textures: HashMap<egui::TextureId, D3d11Texture>,
    scratch_vertices: Vec<GpuVertex>,
    scratch_indices: Vec<u32>,
    scratch_draws: Vec<DrawCall>,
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
            let rtv = create_rtv(&device, &swap_chain)?;

            let mut vs: Option<ID3D11VertexShader> = None;
            device.CreateVertexShader(VS_DXBC, None, Some(&mut vs))?;
            let vs = vs.ok_or(D3d11Error::EmptySwapChain)?;

            let mut ps: Option<ID3D11PixelShader> = None;
            device.CreatePixelShader(PS_DXBC, None, Some(&mut ps))?;
            let ps = ps.ok_or(D3d11Error::EmptySwapChain)?;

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

            let cb_desc = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<ScreenConstants>() as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut constant_buffer: Option<ID3D11Buffer> = None;
            device.CreateBuffer(&cb_desc, None, Some(&mut constant_buffer))?;
            let constant_buffer = constant_buffer.ok_or(D3d11Error::EmptySwapChain)?;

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

            let linear_sampler = create_sampler(&device, D3D11_FILTER_MIN_MAG_MIP_LINEAR)?;
            let nearest_sampler = create_sampler(&device, D3D11_FILTER_MIN_MAG_MIP_POINT)?;

            Ok(Self {
                device,
                context,
                swap_chain,
                rtv: Some(rtv),
                width: init_w,
                height: init_h,
                adapter_name,
                adapter_vendor_id: desc.VendorId,
                adapter_device_id: desc.DeviceId,
                vs,
                ps,
                input_layout,
                constant_buffer,
                blend_state,
                rasterizer_state,
                linear_sampler,
                nearest_sampler,
                vertex_buffer: None,
                vertex_capacity: 0,
                index_buffer: None,
                index_capacity: 0,
                textures: HashMap::new(),
                scratch_vertices: Vec::with_capacity(4096),
                scratch_indices: Vec::with_capacity(8192),
                scratch_draws: Vec::with_capacity(128),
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

        // SAFETY: RTV is unbound and dropped before SwapChain ResizeBuffers.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            self.rtv = None;
            self.context.Flush();
            self.swap_chain.ResizeBuffers(
                0,
                width,
                height,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
            self.rtv = Some(create_rtv(&self.device, &self.swap_chain)?);
        }
        Ok(())
    }

    pub fn render(
        &mut self,
        clear_rgba: [f32; 4],
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
        textures_delta: &egui::TexturesDelta,
    ) -> Result<(), D3d11Error> {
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

        if self.rtv.is_none() {
            // SAFETY: Device and swap chain are live; recreates RTV if previously cleared.
            unsafe {
                self.rtv = Some(create_rtv(&self.device, &self.swap_chain)?);
            }
        }

        let Some(ref rtv) = self.rtv else {
            return Ok(());
        };

        let ppp = pixels_per_point.max(0.1);
        self.scratch_vertices.clear();
        self.scratch_indices.clear();
        self.scratch_draws.clear();

        let w_i32 = self.width as i32;
        let h_i32 = self.height as i32;

        for egui::ClippedPrimitive {
            clip_rect,
            primitive,
        } in primitives
        {
            let egui::epaint::Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }

            let left = ((clip_rect.min.x * ppp).floor() as i32).clamp(0, w_i32);
            let top = ((clip_rect.min.y * ppp).floor() as i32).clamp(0, h_i32);
            let right = ((clip_rect.max.x * ppp).ceil() as i32).clamp(0, w_i32);
            let bottom = ((clip_rect.max.y * ppp).ceil() as i32).clamp(0, h_i32);
            if right <= left || bottom <= top {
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
            self.scratch_draws.push(DrawCall {
                base_vertex,
                index_start,
                index_count,
                texture_id: mesh.texture_id,
                scissor: RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
            });
        }

        // SAFETY: All D3D11 resources belong to `self.device` on this single UI thread.
        unsafe {
            let rtv_slice = [Some(rtv.clone())];
            self.context.OMSetRenderTargets(Some(&rtv_slice), None);
            self.context.ClearRenderTargetView(rtv, &clear_rgba);

            let viewport = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: self.width as f32,
                Height: self.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            self.context.RSSetViewports(Some(&[viewport]));

            if !self.scratch_draws.is_empty() {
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

                for draw in &self.scratch_draws {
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

unsafe fn create_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView, D3d11Error> {
    let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0)? };
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    unsafe {
        device.CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))?;
    }
    rtv.ok_or(D3d11Error::EmptySwapChain)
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
        self.rtv = None;
        self.vertex_buffer = None;
        self.index_buffer = None;
    }
}
