// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(crate) const CHUNK: u64 = 4096;

const GROUPS_MOST: u32 = 65_535;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Row {
    pub(crate) dst: u32,
    pub(crate) src: u32,
    pub(crate) len: u32,
    pub(crate) pad: u32,
}

pub(crate) fn rows(dst: u64, src: u64, len: u64, out: &mut Vec<Row>) -> bool {
    let end = u64::from(u32::MAX);
    if dst.saturating_add(len) > end || src.saturating_add(len) > end {
        return false;
    }
    let mut at = 0;
    while at < len {
        let n = (len - at).min(CHUNK);
        out.push(Row { dst: (dst + at) as u32, src: (src + at) as u32, len: n as u32, pad: 0 });
        at += n;
    }
    true
}

pub(crate) const HLSL: &str = r#"
cbuffer Range : register(b0) {
    uint first;
    uint count;
};
ByteAddressBuffer source : register(t0);
StructuredBuffer<uint4> table : register(t1);
RWByteAddressBuffer dest : register(u0);

uint source_byte(uint at) {
    return (source.Load(at & ~3u) >> ((at & 3u) * 8u)) & 0xffu;
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    if (group.x >= count) {
        return;
    }
    uint4 row = table[first + group.x];
    uint to = row.x;
    uint end = row.x + row.z;
    // The source byte of destination byte b is b + skew (modulo 2^32).
    uint skew = row.y - row.x;
    for (uint word = (to & ~3u) + lane * 4u; word < end; word += 256u) {
        uint lo = max(word, to);
        uint hi = min(word + 4u, end);
        uint value = 0u;
        uint mask = 0u;
        if (lo == word && hi == word + 4u && (skew & 3u) == 0u) {
            value = source.Load(word + skew);
            mask = 0xffffffffu;
        } else {
            for (uint b = lo; b < hi; b++) {
                uint shift = (b - word) * 8u;
                value |= source_byte(b + skew) << shift;
                mask |= 0xffu << shift;
            }
        }
        if (mask == 0xffffffffu) {
            dest.Store(word, value);
        } else {
            uint was;
            dest.InterlockedAnd(word, ~mask, was);
            dest.InterlockedOr(word, value, was);
        }
    }
}
"#;

pub(crate) struct Scatter {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

impl Scatter {
    pub(crate) fn make(device: &ID3D12Device) -> windows::core::Result<Scatter> {
        use windows::core::s;
        let view = |kind: D3D12_ROOT_PARAMETER_TYPE, register: u32| D3D12_ROOT_PARAMETER {
            ParameterType: kind,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 0 },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            view(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            view(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            view(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
        ];
        let root = super::root_signature_from_params(device, &params)?;
        let code = super::compile(HLSL, s!("main"), s!("cs_5_1"))?;
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pso: ID3D12PipelineState = unsafe { device.CreateComputePipelineState(&desc)? };
        Ok(Scatter { root, pso })
    }

    /// # Safety
    /// The list is open; `dest` allows unordered access; every buffer lives until the list has
    /// run; each group's rows read their upload buffer only within the bytes [`rows`] gave
    /// them.
    pub(crate) unsafe fn record(
        &self,
        list: &ID3D12GraphicsCommandList,
        dest: &ID3D12Resource,
        table: u64,
        groups: &[(&ID3D12Resource, u32, u32)],
    ) {
        unsafe {
            if let Ok(list7) = list.cast::<ID3D12GraphicsCommandList7>() {
                let barrier = D3D12_GLOBAL_BARRIER {
                    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                    SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                    AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                };
                list7.Barrier(&[D3D12_BARRIER_GROUP {
                    Type: D3D12_BARRIER_TYPE_GLOBAL,
                    NumBarriers: 1,
                    Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &barrier },
                }]);
            }
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pso);
            list.SetComputeRootShaderResourceView(2, table);
            list.SetComputeRootUnorderedAccessView(3, dest.GetGPUVirtualAddress());
            for &(source, first, count) in groups {
                list.SetComputeRootShaderResourceView(1, source.GetGPUVirtualAddress());
                let mut done = 0;
                while done < count {
                    let n = (count - done).min(GROUPS_MOST);
                    let range = [first + done, n];
                    list.SetComputeRoot32BitConstants(0, 2, range.as_ptr().cast(), 0);
                    list.Dispatch(n, 1, 1);
                    done += n;
                }
            }
        }
    }
}
