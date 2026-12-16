// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use super::super::menu::font::Font;
use super::draw::Vertex;
use crate::host::{Host, compile, root_signature_from_params, transition};

const SHADER: &str = r#"
cbuffer Constants : register(b0) { float2 outputSize; uint outputMode; uint atlasWidth; float white; }
ByteAddressBuffer atlas : register(t0);
struct Vertex { float2 pos; float2 uv; uint color; float4 shape; uint mode; };
StructuredBuffer<Vertex> verts : register(t1);
struct Out {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    float4 color : COLOR;
    nointerpolation float4 shape : TEXCOORD1;
    nointerpolation uint mode : TEXCOORD2;
};
static const uint CORNER[6] = { 0, 1, 2, 2, 1, 3 };
Out vertex(uint id : SV_VertexID) {
    Vertex v = verts[id / 6 * 4 + CORNER[id % 6]];
    Out o;
    o.pos = float4(v.pos.x / outputSize.x * 2 - 1, 1 - v.pos.y / outputSize.y * 2, 0, 1);
    o.uv = v.uv;
    o.color = float4(v.color & 255, (v.color >> 8) & 255, (v.color >> 16) & 255, v.color >> 24) / 255.0;
    o.shape = v.shape;
    o.mode = v.mode;
    return o;
}
float box(float2 p, float2 h, float r) {
    float2 q = abs(p) - h + r;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - r;
}
float cut_box(float2 p, float2 h, float c, uint corners) {
    float2 q = abs(p) - h;
    float d = length(max(q, 0)) + min(max(q.x, q.y), 0);
    static const float2 SIDE[4] = { float2(-1, -1), float2(1, -1), float2(-1, 1), float2(1, 1) };
    [unroll] for (uint k = 0; k < 4; k++) {
        if (corners & (1u << k)) {
            d = max(d, (dot(SIDE[k], p) - (h.x + h.y - c)) * 0.70710678);
        }
    }
    return d;
}
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;
static const float3x3 BT709_TO_BT2020 = {
    0.6274039, 0.3292830, 0.0433131,
    0.0690973, 0.9195404, 0.0113623,
    0.0163914, 0.0880133, 0.8955953
};
float3 pq_encode(float3 y) {
    float3 p = pow(saturate(y), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p), PQ_M2);
}
float4 pixel(Out i) : SV_Target {
    float cover = 1;
    uint kind = i.mode & 255u;
    uint corners = (i.mode >> 8) & 15u;
    if (kind == 1) {
        uint2 t = (uint2)i.uv;
        uint at = t.y * atlasWidth + t.x;
        cover = ((atlas.Load(at & ~3u) >> ((at & 3u) * 8)) & 255) / 255.0;
    } else if (kind == 2) {
        float d = box(i.uv, i.shape.xy, i.shape.z);
        cover = 1 - smoothstep(-i.shape.w, i.shape.w, d);
    } else if (kind == 3) {
        float d = box(i.uv, i.shape.xy, i.shape.z);
        cover = saturate(0.5 - d) - saturate(0.5 - d - i.shape.w);
    } else if (kind == 4) {
        cover = saturate(i.shape.x + 0.5 - abs(i.uv.y));
    } else if (kind == 5) {
        float2 q = float2(i.uv.x - clamp(i.uv.x, 0, i.shape.y), i.uv.y);
        cover = saturate(i.shape.x + 0.5 - length(q));
    } else if (kind == 6) {
        float d = cut_box(i.uv, i.shape.xy, i.shape.z, corners);
        cover = 1 - smoothstep(-i.shape.w, i.shape.w, d);
    } else if (kind == 7) {
        float d = cut_box(i.uv, i.shape.xy, i.shape.z, corners);
        cover = saturate(0.5 - d) - saturate(0.5 - d - i.shape.w);
    } else if (kind == 8) {
        float r = saturate(length(i.uv / max(i.shape.xy, 1)));
        cover = 1 - r * r * (3 - 2 * r);
    }
    float4 c = i.color;
    if (outputMode != 0) {
        c.rgb = c.rgb <= 0.04045 ? c.rgb / 12.92 : pow((c.rgb + 0.055) / 1.055, 2.4);
    }
    if (outputMode == 2) {
        c.rgb = pq_encode(mul(BT709_TO_BT2020, c.rgb) * white);
    }
    float a = c.a * cover;
    return float4(c.rgb * a, a);
}
"#;

pub(crate) struct Buffer {
    resource: ID3D12Resource,
    mapped: *mut u8,
    bytes: u64,
}

unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

impl Buffer {
    fn new(host: &Host, bytes: u64) -> Option<Buffer> {
        let (resource, mapped) = host.upload_buffer(crate::memory::host_pools::Pool::Upload, bytes)?;
        Some(Buffer { resource, mapped, bytes })
    }

    fn address(&self) -> u64 {
        unsafe { self.resource.GetGPUVirtualAddress() }
    }
}

const LEAST_BYTES: u64 = 64 << 10;

pub(crate) fn atlas(host: &Host, font: &Font) -> Option<Buffer> {
    let bytes = (font.pixels.len() as u64).next_multiple_of(4).max(4);
    let buffer = Buffer::new(host, bytes)?;
    unsafe { std::ptr::copy_nonoverlapping(font.pixels.as_ptr(), buffer.mapped, font.pixels.len()) };
    Some(buffer)
}

pub(crate) struct Painter {
    root: ID3D12RootSignature,
    vs: Vec<u8>,
    ps: Vec<u8>,
    pipelines: Vec<(i32, Option<ID3D12PipelineState>)>,
    pool: Vec<Arc<Buffer>>,
}

impl Painter {
    pub(crate) fn new(host: &Host) -> windows::core::Result<Painter> {
        let vs = compile(SHADER, s!("vertex"), s!("vs_5_1"))?;
        let ps = compile(SHADER, s!("pixel"), s!("ps_5_1"))?;
        let constants = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 5 },
            },
        };
        let view = |register: u32, visibility: D3D12_SHADER_VISIBILITY| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
            ShaderVisibility: visibility,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 },
            },
        };
        let root = root_signature_from_params(
            &host.device,
            &[constants, view(0, D3D12_SHADER_VISIBILITY_PIXEL), view(1, D3D12_SHADER_VISIBILITY_VERTEX)],
        )?;
        Ok(Painter { root, vs, ps, pipelines: Vec::new(), pool: Vec::new() })
    }

    pub(crate) fn pipeline(&mut self, host: &Host, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        if let Some((_, p)) = self.pipelines.iter().find(|(f, _)| *f == format.0) {
            return p.clone();
        }
        let made = crate::presentation::planes::make_pipeline(&host.device, &self.root, format, true, &self.vs, &self.ps)
            .map_err(|e| tracing::warn!(error = %e, format = format.0, "overlay: no painter pipeline for this format"))
            .ok();
        self.pipelines.push((format.0, made.clone()));
        made
    }

    pub(crate) fn upload(&mut self, host: &Host, verts: &[Vertex]) -> Option<Arc<Buffer>> {
        let bytes = size_of_val(verts) as u64;
        let free = self.pool.iter().position(|b| Arc::strong_count(b) == 1 && b.bytes >= bytes);
        let buffer = match free {
            Some(i) => self.pool[i].clone(),
            None => {
                self.pool.retain(|b| Arc::strong_count(b) > 1 || b.bytes >= bytes);
                let buffer = Arc::new(Buffer::new(host, bytes.next_power_of_two().max(LEAST_BYTES))?);
                self.pool.push(buffer.clone());
                buffer
            }
        };
        unsafe { std::ptr::copy_nonoverlapping(verts.as_ptr().cast::<u8>(), buffer.mapped, bytes as usize) };
        Some(buffer)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &self,
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        size: [u32; 2],
        pipeline: &ID3D12PipelineState,
        atlas: &Buffer,
        atlas_width: u32,
        quads: &[(&Buffer, usize)],
    ) {
        let (mode, white) = crate::presentation::hdr::painting(format);
        let constants: [u32; 5] = [
            (size[0] as f32).to_bits(),
            (size[1] as f32).to_bits(),
            mode,
            atlas_width,
            (white / 10_000.0).to_bits(),
        ];
        let target = host.rtv(0, Some(back), None);
        unsafe {
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            list.SetGraphicsRootSignature(&self.root);
            list.SetPipelineState(pipeline);
            list.SetGraphicsRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            list.SetGraphicsRootShaderResourceView(1, atlas.address());
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                Width: size[0] as f32,
                Height: size[1] as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]);
            list.RSSetScissorRects(&[RECT { left: 0, top: 0, right: size[0] as i32, bottom: size[1] as i32 }]);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            for &(buffer, n) in quads {
                if n == 0 {
                    continue;
                }
                list.SetGraphicsRootShaderResourceView(2, buffer.address());
                list.DrawInstanced((n * 6) as u32, 1, 0, 0);
            }
            list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_DEST)]);
        }
    }
}
