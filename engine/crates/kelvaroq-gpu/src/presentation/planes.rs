// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::presentation::display::Layout;

mod hdr;
pub(crate) use hdr::{Lit, record_hdr};

const PLANE_HLSL: &str = r#"
Texture2D<float4> plane : register(t0);
SamplerState stretch : register(s0);
struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};
Corner corner(uint i : SV_VertexID) {
    Corner c;
    c.uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    c.at = float4(c.uv.x * 2.0 - 1.0, 1.0 - c.uv.y * 2.0, 0.0, 1.0);
    return c;
}
float4 texel(Corner c) : SV_Target {
    return plane.Sample(stretch, c.uv);
}
"#;

const VIEW_RING_SIZE: u32 = 64;

struct PlaneCompositor {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    made: Mutex<Vec<(i32, bool, Option<ID3D12PipelineState>)>>,
}

unsafe impl Send for PlaneCompositor {}
unsafe impl Sync for PlaneCompositor {}

fn ensure_compositor(device: &ID3D12Device) -> Option<&'static PlaneCompositor> {
    static COMPOSITOR: OnceLock<Option<PlaneCompositor>> = OnceLock::new();
    COMPOSITOR.get_or_init(|| match PlaneCompositor::new(device) {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "present planes: nothing to draw them with, only the first is shown, if it has the window's size");
            None
        }
    })
    .as_ref()
}

impl PlaneCompositor {
    fn new(device: &ID3D12Device) -> windows::core::Result<PlaneCompositor> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let param = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        };
        let sampler = crate::pipeline::sampler_order::layer_linear_clamp(D3D12_SHADER_VISIBILITY_PIXEL);
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 1,
            pParameters: &param,
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEW_RING_SIZE,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(PlaneCompositor {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                made: Mutex::default(),
            })
        }
    }

    fn select_pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, blend: bool) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, pipeline)) = made.iter().find(|m| (m.0, m.1) == (format.0, blend)) {
            return pipeline.clone();
        }
        let pipeline = match self.build_pipeline(device, format, blend) {
            Ok(pipeline) => Some(pipeline),
            Err(e) => {
                tracing::warn!(error = %e, format = format.0, blend, "present planes: no pipeline to draw one, it is not shown");
                None
            }
        };
        made.push((format.0, blend, pipeline.clone()));
        pipeline
    }

    fn build_pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT, blend: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let vs = crate::host::compile(PLANE_HLSL, s!("corner"), s!("vs_5_1"))?;
        let ps = crate::host::compile(PLANE_HLSL, s!("texel"), s!("ps_5_1"))?;
        make_pipeline(device, &self.root, format, blend, &vs, &ps)
    }
}

pub(crate) fn make_pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    format: DXGI_FORMAT,
    blend: bool,
    vs: &[u8],
    ps: &[u8],
) -> windows::core::Result<ID3D12PipelineState> {
    let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
        pShaderBytecode: bytes.as_ptr().cast(),
        BytecodeLength: bytes.len(),
    };
    let mut blending = D3D12_BLEND_DESC::default();
    blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
        BlendEnable: blend.into(),
        SrcBlend: D3D12_BLEND_ONE,
        DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ONE,
        DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        LogicOp: D3D12_LOGIC_OP_NOOP,
        RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
        ..Default::default()
    };
    let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
    targets[0] = format;
    unsafe {
        let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(root),
            VS: code(vs),
            PS: code(ps),
            BlendState: blending,
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_NONE,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            RTVFormats: targets,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        crate::diag::start_memory::watch(crate::diag::start_memory::Made::Own, || "the presentation's planes pipeline".to_owned(), || device.CreateGraphicsPipelineState(&desc))
    }
}

pub(crate) fn picture_size(
    own: [u32; 2],
    over: impl Iterator<Item = [u32; 2]>,
    centred: bool,
) -> [u32; 2] {
    let over: Vec<[u32; 2]> = over.collect();
    let largest = over
        .iter()
        .fold(own, |[w, h], p| [w.max(p[0]), h.max(p[1])]);
    if !centred || over.is_empty() || own[1] == 0 {
        return largest;
    }
    let height = largest[1];
    let width = ((u64::from(own[0]) * u64::from(height) + u64::from(own[1]) / 2)
        / u64::from(own[1])) as u32;
    [
        width.max(over.iter().map(|p| p[0]).max().unwrap_or(0)),
        height,
    ]
}

pub(crate) fn plane_place(size: [u32; 2], picture: [u32; 4], centred: bool) -> [u32; 4] {
    let [x, y, w, h] = picture;
    if !centred || size[0] == 0 || size[1] == 0 || w == 0 || h == 0 {
        return picture;
    }
    let (a, b) = (
        u64::from(size[0]) * u64::from(h),
        u64::from(w) * u64::from(size[1]),
    );
    if a.abs_diff(b) * 100 <= b {
        return picture;
    }
    let scale = (f64::from(w) / f64::from(size[0])).min(f64::from(h) / f64::from(size[1]));
    let pw = ((f64::from(size[0]) * scale).round() as u32).clamp(1, w);
    let ph = ((f64::from(size[1]) * scale).round() as u32).clamp(1, h);
    [x + (w - pw) / 2, y + (h - ph) / 2, pw, ph]
}

pub(crate) fn bars(host: &crate::host::Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, layout: &Layout) {
    let (rects, n) = layout.bars();
    if n == 0 {
        return;
    }
    let target = host.rtv(0, Some(back), None);
    unsafe { list.ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0], Some(&rects[..n])) };
}

pub(crate) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    layout: &Layout,
    format: DXGI_FORMAT,
    plane: &ID3D12Resource,
    viewed: DXGI_FORMAT,
    blend: bool,
) -> bool {
    let Some(pass) = ensure_compositor(&host.device) else { return false };
    let Some(pipeline) = pass.select_pipeline(&host.device, format, blend) else { return false };
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % VIEW_RING_SIZE;
    let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: viewed,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + (slot * pass.step) as usize };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) };
    let target = host.rtv(0, Some(back), None);
    let centred = blend && crate::presentation::display::interface_centred();
    let [x, y, w, h] = if centred {
        let desc = unsafe { plane.GetDesc() };
        let place = plane_place([desc.Width as u32, desc.Height], layout.picture, true);
        crate::presentation::display::set_interface_place(place, layout.picture);
        place
    } else {
        layout.picture
    };
    unsafe {
        host.device.CreateShaderResourceView(plane, Some(&view), cpu);
        crate::diag::view_targets::record_descriptor_write(cpu, Some(plane), "as a pass's view of a plane");
        list.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        list.SetGraphicsRootSignature(&pass.root);
        list.SetPipelineState(&pipeline);
        list.SetGraphicsRootDescriptorTable(0, gpu);
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            TopLeftX: x as f32,
            TopLeftY: y as f32,
            Width: w as f32,
            Height: h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        }]);
        list.RSSetScissorRects(&[RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 }]);
        list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
    crate::diag::ui_image::planes(layout.buffers, [x, y, w, h], 1);
    true
}
