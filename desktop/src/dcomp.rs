//! Hardware-accelerated D3D11 + DirectComposition renderer for per-pixel alpha windows on
//! Windows (`DXGI_ALPHA_MODE_PREMULTIPLIED`).
//!
//! Elsewhere (`not(windows)`) this module is empty.

#![cfg_attr(windows, allow(unsafe_code))]
#![allow(dead_code)]

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::mem::{offset_of, size_of};

    use egui::epaint;
    use windows::Win32::Foundation::{DXGI_STATUS_OCCLUDED, E_FAIL, E_INVALIDARG, HMODULE, HWND, RECT};
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DInclude,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_FLAG, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA,
        D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FILTER_MIN_MAG_MIP_POINT,
        D3D11_FILTER_MIN_POINT_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX, D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
        D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP,
        D3D11_TEXTURE_ADDRESS_MIRROR, D3D11_TEXTURE_ADDRESS_WRAP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, D3D11CreateDevice,
        ID3D11BlendState, ID3D11Buffer, ID3D11ClassLinkage, ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
        ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    };
    use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32_FLOAT, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter,
        IDXGIDevice, IDXGIDevice1, IDXGIFactory2, IDXGIOutput, IDXGISwapChain1,
    };
    use windows::core::{Error, Interface, PCSTR, Result, s};

    const SHADER_SRC: &[u8] = br#"
cbuffer ScreenConstants : register(b0) {
    float2 u_screen_dp;
    float2 _pad;
};

struct VsIn {
    float2 pos : POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

struct PsIn {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
    float4 col : COLOR0;
};

PsIn vs_main(VsIn i) {
    PsIn o;
    o.pos = float4(
        2.0 * i.pos.x / u_screen_dp.x - 1.0,
        1.0 - 2.0 * i.pos.y / u_screen_dp.y,
        0.0,
        1.0
    );
    o.uv = i.uv;
    o.col = i.col;
    return o;
}

Texture2D tex0 : register(t0);
SamplerState samp0 : register(s0);

float4 ps_main(PsIn i) : SV_TARGET {
    return i.col * tex0.Sample(samp0, i.uv);
}
"#;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ScreenConstants {
        u_screen_dp: [f32; 2],
        _pad: [f32; 2],
    }

    const _: () = {
        assert!(size_of::<ScreenConstants>() == 16);
        assert!(size_of::<epaint::Vertex>() == 20);
        assert!(offset_of!(epaint::Vertex, pos) == 0);
        assert!(offset_of!(epaint::Vertex, uv) == 8);
        assert!(offset_of!(epaint::Vertex, color) == 16);
    };

    struct DynBuffer {
        buf: Option<ID3D11Buffer>,
        cap_bytes: usize,
        bind_flag: D3D11_BIND_FLAG,
    }

    impl DynBuffer {
        fn new(bind_flag: D3D11_BIND_FLAG) -> Self {
            Self { buf: None, cap_bytes: 0, bind_flag }
        }

        fn ensure_and_upload<T: Copy>(&mut self, device: &ID3D11Device, ctx: &ID3D11DeviceContext, data: &[T]) -> Result<ID3D11Buffer> {
            let needed = std::mem::size_of_val(data);
            if needed == 0 {
                return Err(Error::from(E_INVALIDARG));
            }
            let needed_u32 = u32::try_from(needed).map_err(|_| Error::from(E_INVALIDARG))?;
            if self.buf.is_none() || needed > self.cap_bytes {
                let min_cap = if self.bind_flag == D3D11_BIND_VERTEX_BUFFER {
                    4096 * size_of::<epaint::Vertex>()
                } else {
                    8192 * size_of::<u32>()
                };
                let new_cap = needed.max(min_cap).next_power_of_two();
                let new_cap_u32 = u32::try_from(new_cap).unwrap_or(needed_u32);
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: new_cap_u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: self.bind_flag.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    MiscFlags: 0,
                    StructureByteStride: 0,
                };
                let mut buf = None;
                unsafe { device.CreateBuffer(&desc, None, Some(&mut buf))? };
                self.buf = buf;
                self.cap_bytes = new_cap_u32 as usize;
            }
            let buf = self.buf.as_ref().ok_or_else(|| Error::from(E_FAIL))?;
            map_write_discard(ctx, buf, data)?;
            Ok(buf.clone())
        }
    }

    struct ScratchBuffers {
        vb: DynBuffer,
        ib: DynBuffer,
        quad_verts: Vec<epaint::Vertex>,
        quad_indices: Vec<u32>,
    }

    impl ScratchBuffers {
        fn new() -> Self {
            Self {
                vb: DynBuffer::new(D3D11_BIND_VERTEX_BUFFER),
                ib: DynBuffer::new(D3D11_BIND_INDEX_BUFFER),
                quad_verts: Vec::new(),
                quad_indices: Vec::new(),
            }
        }
    }

    /// Shared D3D11 device, DirectComposition device, and compiled 2D premultiplied pipeline.
    pub(crate) struct DCompDevice {
        device: ID3D11Device,
        ctx: ID3D11DeviceContext,
        dxgi_factory: IDXGIFactory2,
        dcomp: IDCompositionDevice,
        input_layout: ID3D11InputLayout,
        vs: ID3D11VertexShader,
        ps: ID3D11PixelShader,
        cb_screen: ID3D11Buffer,
        cb_slot: [Option<ID3D11Buffer>; 1],
        sampler_linear: ID3D11SamplerState,
        sampler_slot: [Option<ID3D11SamplerState>; 1],
        extra_samplers: RefCell<HashMap<egui::TextureOptions, ID3D11SamplerState>>,
        blend: ID3D11BlendState,
        rasterizer: ID3D11RasterizerState,
        scratch: RefCell<ScratchBuffers>,
    }

    impl DCompDevice {
        /// Initializes D3D11 (hardware with WARP fallback), DXGI latency 1, DirectComposition, and
        /// all shared 2D shader and pipeline state objects.
        pub(crate) fn new() -> Result<Self> {
            let (device, ctx) = create_d3d_device()?;
            let dxgi_dev1: IDXGIDevice1 = device.cast()?;
            unsafe {
                let _ = dxgi_dev1.SetMaximumFrameLatency(1);
            }
            let adapter: IDXGIAdapter = unsafe { dxgi_dev1.GetAdapter()? };
            let dxgi_factory: IDXGIFactory2 = unsafe { adapter.GetParent()? };
            let dxgi_dev: IDXGIDevice = device.cast()?;
            let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_dev)? };

            let vs_bytes = compile_shader(SHADER_SRC, s!("vs_main"), s!("vs_4_0"))?;
            let ps_bytes = compile_shader(SHADER_SRC, s!("ps_main"), s!("ps_4_0"))?;

            let mut vs = None;
            unsafe { device.CreateVertexShader(&vs_bytes, None::<&ID3D11ClassLinkage>, Some(&mut vs))? };
            let vs = vs.ok_or_else(|| Error::from(E_FAIL))?;

            let mut ps = None;
            unsafe { device.CreatePixelShader(&ps_bytes, None::<&ID3D11ClassLinkage>, Some(&mut ps))? };
            let ps = ps.ok_or_else(|| Error::from(E_FAIL))?;

            let layout_desc = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("POSITION"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: offset_of!(epaint::Vertex, pos) as u32,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("TEXCOORD"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: offset_of!(epaint::Vertex, uv) as u32,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("COLOR"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    InputSlot: 0,
                    AlignedByteOffset: offset_of!(epaint::Vertex, color) as u32,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];
            let mut input_layout = None;
            unsafe { device.CreateInputLayout(&layout_desc, &vs_bytes, Some(&mut input_layout))? };
            let input_layout = input_layout.ok_or_else(|| Error::from(E_FAIL))?;

            let cb_desc = D3D11_BUFFER_DESC {
                ByteWidth: size_of::<ScreenConstants>() as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut cb_screen = None;
            unsafe { device.CreateBuffer(&cb_desc, None, Some(&mut cb_screen))? };
            let cb_screen = cb_screen.ok_or_else(|| Error::from(E_FAIL))?;

            let sampler_linear = create_sampler_state(&device, egui::TextureOptions::LINEAR)?;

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
            let mut blend = None;
            unsafe { device.CreateBlendState(&blend_desc, Some(&mut blend))? };
            let blend = blend.ok_or_else(|| Error::from(E_FAIL))?;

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
            let mut rasterizer = None;
            unsafe { device.CreateRasterizerState(&rast_desc, Some(&mut rasterizer))? };
            let rasterizer = rasterizer.ok_or_else(|| Error::from(E_FAIL))?;

            Ok(Self {
                device,
                ctx,
                dxgi_factory,
                dcomp,
                input_layout,
                vs,
                ps,
                cb_slot: [Some(cb_screen.clone())],
                cb_screen,
                sampler_slot: [Some(sampler_linear.clone())],
                sampler_linear,
                extra_samplers: RefCell::new(HashMap::new()),
                blend,
                rasterizer,
                scratch: RefCell::new(ScratchBuffers::new()),
            })
        }

        /// Uploads premultiplied RGBA8 pixels (such as `tiny_skia::Pixmap::data()`) to a GPU texture
        /// with bilinear clamping.
        pub(crate) fn upload_premul_rgba(&self, w: u32, h: u32, rgba: &[u8]) -> Result<GpuTexture> {
            self.upload_premul_rgba_with_options(w, h, rgba, egui::TextureOptions::LINEAR)
        }

        pub(crate) fn upload_premul_rgba_with_options(&self, w: u32, h: u32, rgba: &[u8], options: egui::TextureOptions) -> Result<GpuTexture> {
            let expected = checked_rgba_bytes(w, h)?;
            if rgba.len() < expected {
                return Err(Error::from(E_INVALIDARG));
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let init = D3D11_SUBRESOURCE_DATA {
                pSysMem: rgba.as_ptr().cast(),
                SysMemPitch: w * 4,
                SysMemSlicePitch: 0,
            };
            let mut tex = None;
            unsafe { self.device.CreateTexture2D(&desc, Some(&init), Some(&mut tex))? };
            let tex = tex.ok_or_else(|| Error::from(E_FAIL))?;
            let mut srv = None;
            unsafe { self.device.CreateShaderResourceView(&tex, None, Some(&mut srv))? };
            let srv = srv.ok_or_else(|| Error::from(E_FAIL))?;
            Ok(GpuTexture { tex, srv, size: [w, h], options })
        }

        /// Draws a batch of textured quads (`[tl, tr, br, bl]`) onto `target` with full-target
        /// scissor clipping and hardware bilinear filtering.
        pub(crate) fn draw_quads(&self, target: &DCompTarget, ppp: f32, quads: &[(&GpuTexture, [epaint::Vertex; 4])]) {
            if quads.is_empty() || target.width_px == 0 || target.height_px == 0 {
                return;
            }
            let Some(max_verts) = quads.len().checked_mul(4) else {
                return;
            };
            if u32::try_from(max_verts).is_err() {
                return;
            }

            target.bind_rtv(self);
            self.bind_pipeline([target.width_px, target.height_px], ppp);
            let scissor = RECT { left: 0, top: 0, right: target.width_px as i32, bottom: target.height_px as i32 };
            unsafe { self.ctx.RSSetScissorRects(Some(&[scissor])) };

            {
                let mut scratch = self.scratch.borrow_mut();
                scratch.quad_verts.clear();
                scratch.quad_indices.clear();
                scratch.quad_verts.reserve(max_verts);
                scratch.quad_indices.reserve(quads.len() * 6);
                for (q, (_, verts)) in quads.iter().enumerate() {
                    let base = (q as u32) * 4;
                    scratch.quad_verts.extend_from_slice(verts);
                    scratch.quad_indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                }
                let ScratchBuffers { vb, ib, quad_verts, quad_indices } = &mut *scratch;
                if let Err(err) = upload_and_bind_geometry(&self.device, &self.ctx, vb, ib, quad_verts, quad_indices) {
                    log::warn!("DComp quad upload failed: {err:?}");
                    return;
                }
            }

            unsafe { self.ctx.PSSetSamplers(0, Some(&self.sampler_slot)) };

            let mut i = 0;
            while i < quads.len() {
                let srv = &quads[i].0.srv;
                let raw = srv.as_raw();
                let mut end = i + 1;
                while end < quads.len() && quads[end].0.srv.as_raw() == raw {
                    end += 1;
                }
                let srv_slot = [Some(srv.clone())];
                unsafe {
                    self.ctx.PSSetShaderResources(0, Some(&srv_slot));
                    self.ctx.DrawIndexed(((end - i) * 6) as u32, (i * 6) as u32, 0);
                }
                i = end;
            }
        }

        /// Commits pending DirectComposition visual-tree updates.
        pub(crate) fn commit(&self) -> Result<()> {
            unsafe { self.dcomp.Commit() }
        }

        /// Returns `true` if the underlying D3D11 device has been lost or reset.
        pub(crate) fn is_device_lost(&self) -> bool {
            unsafe { self.device.GetDeviceRemovedReason().is_err() }
        }

        fn bind_pipeline(&self, screen_px: [u32; 2], ppp: f32) {
            let ppp = ppp.max(0.01);
            let constants = ScreenConstants {
                u_screen_dp: [(screen_px[0] as f32 / ppp).max(1.0), (screen_px[1] as f32 / ppp).max(1.0)],
                _pad: [0.0; 2],
            };
            let _ = map_write_discard(&self.ctx, &self.cb_screen, std::slice::from_ref(&constants));
            let vp = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: screen_px[0] as f32,
                Height: screen_px[1] as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            unsafe {
                self.ctx.IASetInputLayout(&self.input_layout);
                self.ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.ctx.VSSetShader(&self.vs, None);
                self.ctx.VSSetConstantBuffers(0, Some(&self.cb_slot));
                self.ctx.PSSetShader(&self.ps, None);
                self.ctx.OMSetBlendState(&self.blend, None, 0xFFFF_FFFF);
                self.ctx.RSSetState(&self.rasterizer);
                self.ctx.RSSetViewports(Some(&[vp]));
            }
        }

        fn sampler_for(&self, options: egui::TextureOptions) -> ID3D11SamplerState {
            if options == egui::TextureOptions::LINEAR {
                return self.sampler_linear.clone();
            }
            if let Some(existing) = self.extra_samplers.borrow().get(&options) {
                return existing.clone();
            }
            match create_sampler_state(&self.device, options) {
                Ok(samp) => {
                    self.extra_samplers.borrow_mut().insert(options, samp.clone());
                    samp
                }
                Err(_) => self.sampler_linear.clone(),
            }
        }
    }

    /// DirectComposition swapchain target bound to a Win32 `HWND`.
    pub(crate) struct DCompTarget {
        hwnd: HWND,
        rtv: Option<ID3D11RenderTargetView>,
        swap_chain: IDXGISwapChain1,
        visual: IDCompositionVisual,
        target: IDCompositionTarget,
        width_px: u32,
        height_px: u32,
        committed: bool,
    }

    impl DCompTarget {
        /// Creates a premultiplied-alpha flip-sequential DirectComposition swapchain bound to `hwnd`.
        pub(crate) fn new(dev: &DCompDevice, hwnd: windows_sys::Win32::Foundation::HWND, w: u32, h: u32) -> Result<Self> {
            let hwnd = HWND(hwnd);
            if hwnd.is_invalid() {
                return Err(Error::from(E_INVALIDARG));
            }
            let width_px = w.max(1);
            let height_px = h.max(1);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width_px,
                Height: height_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap_chain = unsafe { dev.dxgi_factory.CreateSwapChainForComposition(&dev.device, &desc, None::<&IDXGIOutput>)? };
            let rtv = create_rtv(&dev.device, &swap_chain)?;
            let target = unsafe { dev.dcomp.CreateTargetForHwnd(hwnd, true)? };
            let visual = unsafe { dev.dcomp.CreateVisual()? };
            unsafe {
                visual.SetContent(&swap_chain)?;
                target.SetRoot(&visual)?;
            }
            Ok(Self {
                hwnd,
                rtv: Some(rtv),
                swap_chain,
                visual,
                target,
                width_px,
                height_px,
                committed: false,
            })
        }

        /// Resizes the swapchain backbuffers if `(w, h)` differs from the current size.
        pub(crate) fn resize(&mut self, dev: &DCompDevice, w: u32, h: u32) -> Result<()> {
            let width_px = w.max(1);
            let height_px = h.max(1);
            if self.width_px == width_px && self.height_px == height_px && self.rtv.is_some() {
                return Ok(());
            }
            unsafe { dev.ctx.OMSetRenderTargets(None, None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>) };
            self.rtv = None;
            unsafe {
                self.swap_chain.ResizeBuffers(0, width_px, height_px, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
            self.rtv = Some(create_rtv(&dev.device, &self.swap_chain)?);
            self.width_px = width_px;
            self.height_px = height_px;
            self.committed = false;
            Ok(())
        }

        /// Clears the backbuffer to `clear_rgba`, binds the render target and full viewport, and
        /// prepares the pipeline constants.
        pub(crate) fn begin_frame(&self, dev: &DCompDevice, clear_rgba: [f32; 4]) {
            let Some(rtv) = self.rtv.as_ref() else {
                return;
            };
            unsafe { dev.ctx.ClearRenderTargetView(rtv, &clear_rgba) };
            self.bind_rtv(dev);
            dev.bind_pipeline([self.width_px, self.height_px], 1.0);
            let scissor = RECT { left: 0, top: 0, right: self.width_px as i32, bottom: self.height_px as i32 };
            unsafe { dev.ctx.RSSetScissorRects(Some(&[scissor])) };
        }

        /// Commits the DirectComposition tree if needed and presents the swapchain. Returns `false`
        /// when occluded (`DXGI_STATUS_OCCLUDED`) or on present failure so callers can sleep.
        pub(crate) fn present(&mut self, dev: &DCompDevice, sync: bool) -> bool {
            if !self.committed {
                if let Err(err) = dev.commit() {
                    log::warn!("DComp commit failed: {err:?}");
                    return false;
                }
                self.committed = true;
            }
            let hr = unsafe { self.swap_chain.Present(u32::from(sync), DXGI_PRESENT(0)) };
            if hr == DXGI_STATUS_OCCLUDED {
                return false;
            }
            if hr.is_err() {
                log::warn!("DComp present failed: {hr:?}");
                return false;
            }
            true
        }

        pub(crate) fn size_px(&self) -> [u32; 2] {
            [self.width_px, self.height_px]
        }

        pub(crate) fn hwnd(&self) -> windows_sys::Win32::Foundation::HWND {
            self.hwnd.0
        }

        fn bind_rtv(&self, dev: &DCompDevice) {
            if self.rtv.is_some() {
                unsafe {
                    dev.ctx.OMSetRenderTargets(
                        Some(std::slice::from_ref(&self.rtv)),
                        None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>,
                    );
                }
            }
        }
    }

    /// GPU-resident RGBA8 texture and shader resource view.
    pub(crate) struct GpuTexture {
        pub(crate) tex: ID3D11Texture2D,
        pub(crate) srv: ID3D11ShaderResourceView,
        pub(crate) size: [u32; 2],
        options: egui::TextureOptions,
    }

    impl GpuTexture {
        /// Uploads an `egui::ColorImage` to a new GPU texture.
        pub(crate) fn from_color_image(dev: &DCompDevice, img: &egui::ColorImage, options: egui::TextureOptions) -> Result<Self> {
            let w = u32::try_from(img.width()).map_err(|_| Error::from(E_INVALIDARG))?;
            let h = u32::try_from(img.height()).map_err(|_| Error::from(E_INVALIDARG))?;
            dev.upload_premul_rgba_with_options(w, h, img.as_raw(), options)
        }

        /// Updates the entire texture or a sub-rectangle (`pos = Some([x, y])`) with premultiplied
        /// RGBA8 pixel data.
        pub(crate) fn update_premul_rgba(&mut self, dev: &DCompDevice, pos: Option<[u32; 2]>, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
            if w == 0 || h == 0 {
                return Ok(());
            }
            let expected = checked_rgba_bytes(w, h)?;
            if rgba.len() < expected {
                return Err(Error::from(E_INVALIDARG));
            }
            let [ox, oy] = pos.unwrap_or([0, 0]);
            let Some(right) = ox.checked_add(w) else {
                return Err(Error::from(E_INVALIDARG));
            };
            let Some(bottom) = oy.checked_add(h) else {
                return Err(Error::from(E_INVALIDARG));
            };
            if right > self.size[0] || bottom > self.size[1] {
                return Err(Error::from(E_INVALIDARG));
            }
            let region = (pos.is_some() || w != self.size[0] || h != self.size[1]).then_some(D3D11_BOX {
                left: ox,
                top: oy,
                front: 0,
                right,
                bottom,
                back: 1,
            });
            unsafe {
                dev.ctx.UpdateSubresource(&self.tex, 0, region.as_ref().map(|b| b as *const _), rgba.as_ptr().cast(), w * 4, 0);
            }
            Ok(())
        }

        /// Updates an existing texture (full or partial) from an `egui::ColorImage`.
        pub(crate) fn update_color_image(&mut self, dev: &DCompDevice, pos: Option<[u32; 2]>, img: &egui::ColorImage, options: egui::TextureOptions) -> Result<()> {
            let w = u32::try_from(img.width()).map_err(|_| Error::from(E_INVALIDARG))?;
            let h = u32::try_from(img.height()).map_err(|_| Error::from(E_INVALIDARG))?;
            self.update_premul_rgba(dev, pos, w, h, img.as_raw())?;
            self.options = options;
            Ok(())
        }
    }

    /// Texture manager and clipped-mesh renderer for `egui` output on a `DCompDevice`.
    #[derive(Default)]
    pub(crate) struct EguiPainter {
        textures: HashMap<egui::TextureId, GpuTexture>,
        pending_free: Vec<egui::TextureId>,
    }

    impl EguiPainter {
        pub(crate) fn new() -> Self {
            Self::default()
        }

        /// Applies `delta.set` uploads/updates immediately and queues `delta.free` to be released
        /// after [`Self::paint_primitives`].
        pub(crate) fn apply_textures(&mut self, dev: &DCompDevice, delta: &mut egui::TexturesDelta) {
            self.free_pending();
            #[allow(clippy::iter_over_hash_type)]
            for (id, image_deltas) in delta.set.drain() {
                self.pending_free.retain(|f| *f != id);
                for img_delta in image_deltas {
                    self.apply_image_delta(dev, id, &img_delta);
                }
            }
            #[allow(clippy::iter_over_hash_type)]
            for id in delta.free.drain() {
                self.pending_free.push(id);
            }
        }

        /// Paints `egui::ClippedPrimitive` meshes onto the currently bound render target and then
        /// releases any textures queued for freeing by [`Self::apply_textures`].
        pub(crate) fn paint_primitives(&mut self, dev: &DCompDevice, screen_px: [u32; 2], ppp: f32, primitives: &[egui::ClippedPrimitive]) {
            if screen_px[0] > 0 && screen_px[1] > 0 && !primitives.is_empty() {
                dev.bind_pipeline(screen_px, ppp);
                let mut last_srv = std::ptr::null_mut();
                let mut last_opts: Option<egui::TextureOptions> = None;

                for egui::ClippedPrimitive { clip_rect, primitive } in primitives {
                    let Some(scissor) = clip_rect_px(screen_px, ppp.max(0.01), *clip_rect) else {
                        continue;
                    };
                    let egui::epaint::Primitive::Mesh(mesh) = primitive else {
                        continue;
                    };
                    if mesh.vertices.is_empty() || mesh.indices.is_empty() || !mesh.is_valid() {
                        continue;
                    }
                    let Some(tex) = self.textures.get(&mesh.texture_id) else {
                        log::warn!("DComp missing egui texture {:?}", mesh.texture_id);
                        continue;
                    };

                    {
                        let mut scratch = dev.scratch.borrow_mut();
                        let ScratchBuffers { vb, ib, .. } = &mut *scratch;
                        if let Err(err) = upload_and_bind_geometry(&dev.device, &dev.ctx, vb, ib, &mesh.vertices, &mesh.indices) {
                            log::warn!("DComp mesh upload failed: {err:?}");
                            continue;
                        }
                    }

                    if last_opts != Some(tex.options) {
                        let samp = [Some(dev.sampler_for(tex.options))];
                        unsafe { dev.ctx.PSSetSamplers(0, Some(&samp)) };
                        last_opts = Some(tex.options);
                    }
                    let raw_srv = tex.srv.as_raw();
                    if raw_srv != last_srv {
                        let srv_slot = [Some(tex.srv.clone())];
                        unsafe { dev.ctx.PSSetShaderResources(0, Some(&srv_slot)) };
                        last_srv = raw_srv;
                    }
                    unsafe {
                        dev.ctx.RSSetScissorRects(Some(&[scissor]));
                        dev.ctx.DrawIndexed(mesh.indices.len() as u32, 0, 0);
                    }
                }
            }
            self.free_pending();
        }

        /// Releases any textures queued by `TexturesDelta::free`.
        pub(crate) fn free_pending(&mut self) {
            for id in self.pending_free.drain(..) {
                self.textures.remove(&id);
            }
        }

        pub(crate) fn texture(&self, id: egui::TextureId) -> Option<&GpuTexture> {
            self.textures.get(&id)
        }

        pub(crate) fn texture_count(&self) -> usize {
            self.textures.len()
        }

        fn apply_image_delta(&mut self, dev: &DCompDevice, id: egui::TextureId, delta: &egui::epaint::ImageDelta) {
            let egui::ImageData::Color(image) = &delta.image;
            let (Ok(w), Ok(h)) = (u32::try_from(image.width()), u32::try_from(image.height())) else {
                return;
            };
            if w == 0 || h == 0 {
                return;
            }
            if let Some([px, py]) = delta.pos {
                let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py)) else {
                    return;
                };
                if let Some(existing) = self.textures.get_mut(&id) {
                    if let Err(err) = existing.update_color_image(dev, Some([px, py]), image, delta.options) {
                        log::warn!("DComp partial texture update failed for {id:?}: {err:?}");
                    }
                } else {
                    log::warn!("DComp partial update for unknown texture {id:?}");
                }
            } else if let Some(existing) = self.textures.get_mut(&id)
                && existing.size == [w, h]
            {
                if let Err(err) = existing.update_color_image(dev, None, image, delta.options) {
                    log::warn!("DComp full texture update failed for {id:?}: {err:?}");
                }
            } else {
                match GpuTexture::from_color_image(dev, image, delta.options) {
                    Ok(tex) => {
                        self.textures.insert(id, tex);
                    }
                    Err(err) => {
                        log::warn!("DComp texture upload failed ({w}x{h}) for {id:?}: {err:?}");
                    }
                }
            }
        }
    }

    fn create_d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
        let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
        let mut last_err = None;
        for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let mut device = None;
            let mut ctx = None;
            let res = unsafe {
                D3D11CreateDevice(
                    None::<&IDXGIAdapter>,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut ctx),
                )
            };
            match res {
                Ok(()) => {
                    if let (Some(d), Some(c)) = (device, ctx) {
                        return Ok((d, c));
                    }
                    last_err = Some(Error::from(E_FAIL));
                }
                Err(err) => last_err = Some(err),
            }
        }
        Err(last_err.unwrap_or_else(|| Error::from(E_FAIL)))
    }

    fn compile_shader(source: &[u8], entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
        let mut code = None;
        let mut errs = None;
        let res = unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                s!("dcomp_2d.hlsl"),
                None,
                None::<&ID3DInclude>,
                entry,
                target,
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                Some(&mut errs),
            )
        };
        if let Err(err) = res {
            if let Some(blob) = errs {
                let ptr = unsafe { blob.GetBufferPointer() }.cast::<u8>();
                let len = unsafe { blob.GetBufferSize() };
                if !ptr.is_null() && len > 0 {
                    let msg = unsafe { std::slice::from_raw_parts(ptr, len) };
                    log::error!("HLSL compile error: {}", String::from_utf8_lossy(msg));
                }
            }
            return Err(err);
        }
        let blob = code.ok_or_else(|| Error::from(E_FAIL))?;
        let ptr = unsafe { blob.GetBufferPointer() }.cast::<u8>();
        let len = unsafe { blob.GetBufferSize() };
        if ptr.is_null() || len == 0 {
            return Err(Error::from(E_FAIL));
        }
        Ok(unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec())
    }

    fn create_sampler_state(device: &ID3D11Device, options: egui::TextureOptions) -> Result<ID3D11SamplerState> {
        let filter = match (options.magnification, options.minification) {
            (egui::TextureFilter::Nearest, egui::TextureFilter::Nearest) => D3D11_FILTER_MIN_MAG_MIP_POINT,
            (egui::TextureFilter::Nearest, egui::TextureFilter::Linear) => D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT,
            (egui::TextureFilter::Linear, egui::TextureFilter::Nearest) => D3D11_FILTER_MIN_POINT_MAG_MIP_LINEAR,
            (egui::TextureFilter::Linear, egui::TextureFilter::Linear) => D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        };
        let address = match options.wrap_mode {
            egui::TextureWrapMode::ClampToEdge => D3D11_TEXTURE_ADDRESS_CLAMP,
            egui::TextureWrapMode::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
            egui::TextureWrapMode::MirroredRepeat => D3D11_TEXTURE_ADDRESS_MIRROR,
        };
        let desc = D3D11_SAMPLER_DESC {
            Filter: filter,
            AddressU: address,
            AddressV: address,
            AddressW: address,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: D3D11_FLOAT32_MAX,
        };
        let mut samp = None;
        unsafe { device.CreateSamplerState(&desc, Some(&mut samp))? };
        samp.ok_or_else(|| Error::from(E_FAIL))
    }

    fn create_rtv(device: &ID3D11Device, swap_chain: &IDXGISwapChain1) -> Result<ID3D11RenderTargetView> {
        let back_buf: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0)? };
        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&back_buf, None, Some(&mut rtv))? };
        rtv.ok_or_else(|| Error::from(E_FAIL))
    }

    fn map_write_discard<T: Copy>(ctx: &ID3D11DeviceContext, buf: &ID3D11Buffer, data: &[T]) -> Result<()> {
        let bytes = std::mem::size_of_val(data);
        if bytes == 0 {
            return Ok(());
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            ctx.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), mapped.pData.cast::<u8>(), bytes);
            ctx.Unmap(buf, 0);
        }
        Ok(())
    }

    fn upload_and_bind_geometry(
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        vb: &mut DynBuffer,
        ib: &mut DynBuffer,
        vertices: &[epaint::Vertex],
        indices: &[u32],
    ) -> Result<()> {
        let vb_buf = vb.ensure_and_upload(device, ctx, vertices)?;
        let ib_buf = ib.ensure_and_upload(device, ctx, indices)?;
        let stride = size_of::<epaint::Vertex>() as u32;
        let offset = 0u32;
        let vb_slot = [Some(vb_buf)];
        unsafe {
            ctx.IASetVertexBuffers(0, 1, Some(vb_slot.as_ptr()), Some(&stride), Some(&offset));
            ctx.IASetIndexBuffer(&ib_buf, DXGI_FORMAT_R32_UINT, 0);
        }
        Ok(())
    }

    fn checked_rgba_bytes(w: u32, h: u32) -> Result<usize> {
        if w == 0 || h == 0 {
            return Err(Error::from(E_INVALIDARG));
        }
        (w as usize)
            .checked_mul(h as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| Error::from(E_INVALIDARG))
    }

    fn clip_rect_px(screen_px: [u32; 2], ppp: f32, clip_rect: egui::Rect) -> Option<RECT> {
        if !clip_rect.is_positive() {
            return None;
        }
        let w = screen_px[0] as i32;
        let h = screen_px[1] as i32;
        let min_x = (ppp * clip_rect.min.x).round().clamp(0.0, w as f32) as i32;
        let min_y = (ppp * clip_rect.min.y).round().clamp(0.0, h as f32) as i32;
        let max_x = (ppp * clip_rect.max.x).round().clamp(min_x as f32, w as f32) as i32;
        let max_y = (ppp * clip_rect.max.y).round().clamp(min_y as f32, h as f32) as i32;
        if min_x >= max_x || min_y >= max_y {
            return None;
        }
        Some(RECT { left: min_x, top: min_y, right: max_x, bottom: max_y })
    }

    #[cfg(test)]
    mod tests {
        use std::sync::Once;

        use egui::epaint::ImageDelta;
        use egui::{ClippedPrimitive, Color32, ColorImage, ImageData, Mesh, Pos2, Rect, TextureId, TextureOptions, TextureWrapMode, TexturesDelta, pos2};
        use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
        use windows::Win32::Graphics::Direct3D11::{D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_USAGE_STAGING};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows::core::w;

        use super::*;

        struct TestWindow(HWND);

        impl TestWindow {
            fn new_hidden(w: i32, h: i32) -> Self {
                static REGISTER: Once = Once::new();
                let cls = w!("cm-dcomp-test-win");
                let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
                REGISTER.call_once(|| {
                    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
                        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
                    }
                    let wc = WNDCLASSEXW {
                        cbSize: size_of::<WNDCLASSEXW>() as u32,
                        lpfnWndProc: Some(wndproc),
                        hInstance: hinst.into(),
                        lpszClassName: cls,
                        ..Default::default()
                    };
                    unsafe { RegisterClassExW(&wc) };
                });
                let hwnd = unsafe {
                    CreateWindowExW(
                        WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                        cls,
                        w!("dcomp-test"),
                        WS_POPUP,
                        0,
                        0,
                        w,
                        h,
                        None,
                        None,
                        Some(hinst.into()),
                        None,
                    )
                }
                .expect("CreateWindowExW");
                Self(hwnd)
            }
        }

        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }

        fn read_backbuffer_bgra(dev: &DCompDevice, target: &DCompTarget) -> Vec<u8> {
            let [w, h] = target.size_px();
            let back_buf: ID3D11Texture2D = unsafe { target.swap_chain.GetBuffer(0).expect("GetBuffer") };
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging = None;
            unsafe { dev.device.CreateTexture2D(&desc, None, Some(&mut staging)).expect("staging tex") };
            let staging = staging.expect("staging");
            unsafe { dev.ctx.CopyResource(&staging, &back_buf) };
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe { dev.ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).expect("map staging") };
            let row_bytes = (w as usize) * 4;
            let mut out = vec![0u8; row_bytes * (h as usize)];
            for y in 0..(h as usize) {
                let src_row = unsafe { mapped.pData.cast::<u8>().add(y * (mapped.RowPitch as usize)) };
                unsafe {
                    std::ptr::copy_nonoverlapping(src_row, out.as_mut_ptr().add(y * row_bytes), row_bytes);
                }
            }
            unsafe { dev.ctx.Unmap(&staging, 0) };
            out
        }

        fn px_bgra(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
            let idx = ((y * w + x) as usize) * 4;
            [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
        }

        #[test]
        fn clip_rect_clamps_and_rejects_empty_regions() {
            assert!(clip_rect_px([64, 64], 1.5, Rect::NOTHING).is_none());
            assert!(clip_rect_px([64, 64], 1.5, Rect::from_min_max(pos2(-20.0, 0.0), pos2(-1.0, 10.0))).is_none());
            let r = clip_rect_px([64, 48], 2.0, Rect::from_min_max(pos2(-4.0, 3.0), pos2(40.0, 12.5))).expect("visible");
            assert_eq!((r.left, r.top, r.right, r.bottom), (0, 6, 64, 25));
        }

        #[test]
        fn dcomp_device_target_quads_and_egui_mesh_render_and_present_cleanly() {
            let dev = DCompDevice::new().expect("DCompDevice::new");
            let win = TestWindow::new_hidden(64, 64);
            let mut target = DCompTarget::new(&dev, win.0.0, 64, 64).expect("DCompTarget::new");
            assert_eq!(target.size_px(), [64, 64]);
            assert_eq!(target.hwnd(), win.0.0);

            // Direct premultiplied RGBA upload for draw_quads (white + tinted second texture).
            let white_rgba = [255u8; 4 * 4 * 4];
            let white_tex = dev.upload_premul_rgba(4, 4, &white_rgba).expect("upload_premul_rgba");
            let blue_rgba = [0u8, 0, 255, 255].repeat(4);
            let blue_tex = dev.upload_premul_rgba(2, 2, &blue_rgba).expect("upload blue tex");
            let quad_verts = [
                epaint::Vertex { pos: pos2(8.0, 8.0), uv: pos2(0.0, 0.0), color: Color32::from_rgba_premultiplied(200, 100, 50, 240) },
                epaint::Vertex { pos: pos2(28.0, 8.0), uv: pos2(1.0, 0.0), color: Color32::from_rgba_premultiplied(200, 100, 50, 240) },
                epaint::Vertex { pos: pos2(28.0, 28.0), uv: pos2(1.0, 1.0), color: Color32::from_rgba_premultiplied(200, 100, 50, 240) },
                epaint::Vertex { pos: pos2(8.0, 28.0), uv: pos2(0.0, 1.0), color: Color32::from_rgba_premultiplied(200, 100, 50, 240) },
            ];
            let blue_quad = [
                epaint::Vertex { pos: pos2(36.0, 8.0), uv: pos2(0.0, 0.0), color: Color32::WHITE },
                epaint::Vertex { pos: pos2(56.0, 8.0), uv: pos2(1.0, 0.0), color: Color32::WHITE },
                epaint::Vertex { pos: pos2(56.0, 28.0), uv: pos2(1.0, 1.0), color: Color32::WHITE },
                epaint::Vertex { pos: pos2(36.0, 28.0), uv: pos2(0.0, 1.0), color: Color32::WHITE },
            ];

            // EguiPainter full + resize + partial ColorImage upload + ClippedPrimitive::Mesh + free.
            let mut painter = EguiPainter::new();
            let tex_id = TextureId::Managed(0);
            let mut delta = TexturesDelta::default();
            delta.push(tex_id, ImageDelta::full(ImageData::Color(ColorImage::filled([4, 4], Color32::WHITE).into()), TextureOptions::NEAREST));
            painter.apply_textures(&dev, &mut delta);
            assert_eq!(painter.texture_count(), 1);

            let mut grow_and_partial = TexturesDelta::default();
            grow_and_partial.push(tex_id, ImageDelta::full(ImageData::Color(ColorImage::filled([8, 8], Color32::WHITE).into()), TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            }));
            grow_and_partial.push(tex_id, ImageDelta::partial([2, 2], ColorImage::filled([4, 4], Color32::from_rgb(0, 255, 0)), TextureOptions::NEAREST));
            grow_and_partial.free(tex_id);
            painter.apply_textures(&dev, &mut grow_and_partial);
            assert!(painter.texture(tex_id).is_some(), "freed texture stays bound until after paint_primitives");

            // Draw a clipped green quad (2 triangles) from the partial-updated region [0.5, 0.5]..[0.7, 0.7].
            let mut mesh = Mesh::with_texture(tex_id);
            let g_uv = pos2(0.5, 0.5);
            mesh.vertices = vec![
                epaint::Vertex { pos: pos2(8.0, 36.0), uv: g_uv, color: Color32::WHITE },
                epaint::Vertex { pos: pos2(48.0, 36.0), uv: g_uv, color: Color32::WHITE },
                epaint::Vertex { pos: pos2(48.0, 56.0), uv: g_uv, color: Color32::WHITE },
                epaint::Vertex { pos: pos2(8.0, 56.0), uv: g_uv, color: Color32::WHITE },
            ];
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            let prim = ClippedPrimitive {
                clip_rect: Rect::from_min_max(pos2(8.0, 36.0), pos2(24.0, 56.0)),
                primitive: egui::epaint::Primitive::Mesh(mesh),
            };

            target.begin_frame(&dev, [0.0; 4]);
            dev.draw_quads(&target, 1.0, &[(&white_tex, quad_verts), (&white_tex, quad_verts), (&blue_tex, blue_quad)]);
            painter.paint_primitives(&dev, target.size_px(), 1.0, &[prim]);
            assert_eq!(painter.texture_count(), 0, "pending free runs right after paint_primitives");

            let fb = read_backbuffer_bgra(&dev, &target);
            // Outside all quads: pure transparent zero.
            assert_eq!(px_bgra(&fb, 64, 2, 2), [0, 0, 0, 0]);
            // White quad tinted by premul (200, 100, 50, 240) twice over transparent (note: 2 draws blend over each other;
            // blue_quad drawn once has exact pure blue BGRA [255, 0, 0, 255]).
            assert_eq!(px_bgra(&fb, 64, 44, 16), [255, 0, 0, 255]);
            let tint_px = px_bgra(&fb, 64, 16, 16);
            assert!(tint_px[2] > tint_px[1] && tint_px[1] > tint_px[0] && tint_px[3] >= 240, "expected R>G>B premul blend, got {tint_px:?}");
            // Partial-updated green egui mesh inside clip_rect [8..24, 36..56] is pure green BGRA [0, 255, 0, 255].
            assert_eq!(px_bgra(&fb, 64, 16, 46), [0, 255, 0, 255]);
            // Same mesh outside scissor clip_rect (x = 32 > 24) stays transparent [0, 0, 0, 0].
            assert_eq!(px_bgra(&fb, 64, 32, 46), [0, 0, 0, 0]);

            let _presented = target.present(&dev, false);

            // Resize path drops RTV, resizes swapchain buffers, redraws and presents again.
            target.resize(&dev, 96, 48).expect("DCompTarget::resize");
            assert_eq!(target.size_px(), [96, 48]);
            target.begin_frame(&dev, [0.0; 4]);
            dev.draw_quads(&target, 1.5, &[(&blue_tex, blue_quad)]);
            let _presented = target.present(&dev, false);
            assert!(!dev.is_device_lost());
        }

        #[test]
        fn dynamic_buffers_grow_cleanly_for_large_batches() {
            let dev = DCompDevice::new().expect("DCompDevice::new");
            let win = TestWindow::new_hidden(64, 64);
            let mut target = DCompTarget::new(&dev, win.0.0, 64, 64).expect("DCompTarget::new");
            let tex = dev.upload_premul_rgba(2, 2, &[255u8; 16]).expect("upload");
            let v = [
                epaint::Vertex { pos: pos2(0.0, 0.0), uv: Pos2::ZERO, color: Color32::WHITE },
                epaint::Vertex { pos: pos2(4.0, 0.0), uv: pos2(1.0, 0.0), color: Color32::WHITE },
                epaint::Vertex { pos: pos2(4.0, 4.0), uv: pos2(1.0, 1.0), color: Color32::WHITE },
                epaint::Vertex { pos: pos2(0.0, 4.0), uv: pos2(0.0, 1.0), color: Color32::WHITE },
            ];
            // 1500 quads = 6000 vertices (> 4096 initial VB capacity), forcing VB and IB growth.
            let quads: Vec<(&GpuTexture, [epaint::Vertex; 4])> = vec![(&tex, v); 1500];
            target.begin_frame(&dev, [0.0; 4]);
            dev.draw_quads(&target, 1.0, &quads);
            let _ = target.present(&dev, false);
            assert!(!dev.is_device_lost());
        }
    }
}

#[cfg(windows)]
#[allow(unused_imports)]
pub(crate) use imp::{DCompDevice, DCompTarget, EguiPainter, GpuTexture};
