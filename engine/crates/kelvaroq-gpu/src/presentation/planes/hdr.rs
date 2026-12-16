// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::presentation::display::Layout;
use crate::presentation::hdr;

pub(super) const HDR_HLSL: &str = r#"
Texture2D<float4> scene : register(t0);
Texture2D<float4> ui : register(t1);
SamplerState stretch : register(s0);
cbuffer Compose : register(b0) {
    uint scene_transfer;
    uint scene_primaries;
    uint has_ui;
    uint out_pq;
    float white;
};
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
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;
float3 pq_decode(float3 e) {
    float3 p = pow(saturate(e), 1.0 / PQ_M2);
    return pow(max(p - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * p), 1.0 / PQ_M1);
}
float3 pq_encode(float3 y) {
    float3 p = pow(saturate(y), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p), PQ_M2);
}
static const float3x3 BT709_TO_BT2020 = {
    0.6274039, 0.3292830, 0.0433131,
    0.0690973, 0.9195404, 0.0113623,
    0.0163914, 0.0880133, 0.8955953
};
static const float3x3 P3_TO_BT2020 = {
    0.7538330, 0.1985974, 0.0475696,
    0.0457438, 0.9417772, 0.0124789,
    -0.0012103, 0.0176017, 0.9836086
};
static const float3x3 BT2020_TO_BT709 = {
    1.6604910, -0.5876411, -0.0728499,
    -0.1245505, 1.1328999, -0.0083494,
    -0.0181508, -0.1005789, 1.1187297
};
float3 scene_light(float3 c) {
    float3 l;
    if (scene_transfer == 2) {
        l = pq_decode(c);
    } else if (scene_transfer == 1) {
        l = max(c, 0.0);
    } else {
        l = pow(saturate(c), 2.2) * white;
    }
    if (scene_primaries == 0) {
        l = mul(BT709_TO_BT2020, l);
    } else if (scene_primaries == 1) {
        l = mul(P3_TO_BT2020, l);
    }
    return l;
}
float4 compose(Corner c) : SV_Target {
    float3 l = scene_light(scene.Sample(stretch, c.uv).rgb);
    if (has_ui != 0) {
        float4 o = ui.Sample(stretch, c.uv);
        float a = saturate(o.a);
        float3 colour = a > 0.0 ? saturate(o.rgb / a) : float3(0.0, 0.0, 0.0);
        float3 u = mul(BT709_TO_BT2020, pow(colour, 2.2)) * white;
        l = u * a + l * (1.0 - a);
    }
    if (out_pq != 0) {
        return float4(pq_encode(l), 1.0);
    }
    float3 s = saturate(mul(BT2020_TO_BT709, l) / white);
    return float4(pow(s, 1.0 / 2.2), 1.0);
}
"#;

const VIEW_PAIRS: u32 = 64;

pub(crate) struct Lit<'a> {
    pub(crate) texture: &'a ID3D12Resource,
    pub(crate) viewed: DXGI_FORMAT,
    pub(crate) space: u32,
}

pub(super) fn constants(scene: u32, interface: bool, out_pq: bool, white_nits: f32) -> [u32; 5] {
    let (transfer, primaries) = hdr::decoding(scene);
    [
        transfer,
        primaries,
        u32::from(interface),
        u32::from(out_pq),
        (white_nits / 10_000.0).to_bits(),
    ]
}

pub(super) struct HdrCompositor {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    vs: Vec<u8>,
    ps: Vec<u8>,
    made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
}

unsafe impl Send for HdrCompositor {}
unsafe impl Sync for HdrCompositor {}

fn ensure(device: &ID3D12Device) -> Option<&'static HdrCompositor> {
    static PASS: OnceLock<Option<HdrCompositor>> = OnceLock::new();
    PASS.get_or_init(|| match HdrCompositor::new(device) {
        Ok(pass) => Some(pass),
        Err(e) => {
            tracing::warn!(error = %e, "HDR: no composition pass; the title's HDR planes are not shown");
            None
        }
    })
    .as_ref()
}

impl HdrCompositor {
    pub(super) fn new(device: &ID3D12Device) -> windows::core::Result<HdrCompositor> {
        use windows::core::s;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 2,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: 5,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: 1,
                        pDescriptorRanges: &range,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let sampler =
            crate::pipeline::sampler_order::layer_linear_clamp(D3D12_SHADER_VISIBILITY_PIXEL);
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let vs = crate::host::compile(HDR_HLSL, s!("corner"), s!("vs_5_1"))?;
        let ps = crate::host::compile(HDR_HLSL, s!("compose"), s!("ps_5_1"))?;
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap =
                device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEW_PAIRS * 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
            Ok(HdrCompositor {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                vs,
                ps,
                made: Mutex::default(),
            })
        }
    }

    fn pipeline(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, pipeline)) = made.iter().find(|m| m.0 == format.0) {
            return pipeline.clone();
        }
        let pipeline = super::make_pipeline(device, &self.root, format, false, &self.vs, &self.ps)
            .map_err(|e| tracing::warn!(error = %e, format = format.0, "HDR: no composition pipeline for this format"))
            .ok();
        made.push((format.0, pipeline.clone()));
        pipeline
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        target: D3D12_CPU_DESCRIPTOR_HANDLE,
        place: [u32; 4],
        format: DXGI_FORMAT,
        scene: &Lit<'_>,
        interface: Option<&Lit<'_>>,
        out_pq: bool,
        white_nits: f32,
    ) -> bool {
        let Some(pipeline) = self.pipeline(device, format) else {
            return false;
        };
        let pair = self.next.fetch_add(1, Ordering::Relaxed) % VIEW_PAIRS;
        let cpu = |k: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + ((pair * 2 + k) * self.step) as usize,
        };
        let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: self.gpu + u64::from(pair * 2 * self.step),
        };
        let view = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        let constants = constants(scene.space, interface.is_some(), out_pq, white_nits);
        let [x, y, w, h] = place;
        unsafe {
            device.CreateShaderResourceView(scene.texture, Some(&view(scene.viewed)), cpu(0));
            crate::diag::view_targets::record_descriptor_write(
                cpu(0),
                Some(scene.texture),
                "as the HDR composition's view of the scene",
            );
            match interface {
                Some(ui) => {
                    device.CreateShaderResourceView(ui.texture, Some(&view(ui.viewed)), cpu(1));
                    crate::diag::view_targets::record_descriptor_write(
                        cpu(1),
                        Some(ui.texture),
                        "as the HDR composition's view of the interface",
                    );
                }
                None => device.CreateShaderResourceView(
                    None::<&ID3D12Resource>,
                    Some(&view(DXGI_FORMAT_R8G8B8A8_UNORM)),
                    cpu(1),
                ),
            }
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRoot32BitConstants(
                0,
                constants.len() as u32,
                constants.as_ptr().cast(),
                0,
            );
            list.SetGraphicsRootDescriptorTable(1, gpu);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                TopLeftX: x as f32,
                TopLeftY: y as f32,
                Width: w as f32,
                Height: h as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]);
            list.RSSetScissorRects(&[RECT {
                left: x as i32,
                top: y as i32,
                right: (x + w) as i32,
                bottom: (y + h) as i32,
            }]);
            list.IASetPrimitiveTopology(
                windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            );
            list.DrawInstanced(3, 1, 0, 0);
        }
        true
    }
}

pub(crate) fn record_hdr(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    layout: &Layout,
    format: DXGI_FORMAT,
    scene: &Lit<'_>,
    interface: Option<&Lit<'_>>,
) -> bool {
    let Some(pass) = ensure(&host.device) else {
        return false;
    };
    let target = host.rtv(0, Some(back), None);
    let drawn = pass.draw(
        &host.device,
        list,
        target,
        layout.picture,
        format,
        scene,
        interface,
        hdr::output_pq(),
        hdr::ui_white(),
    );
    if drawn {
        crate::diag::ui_image::planes(
            layout.buffers,
            layout.picture,
            1 + u64::from(interface.is_some()),
        );
    }
    drawn
}
