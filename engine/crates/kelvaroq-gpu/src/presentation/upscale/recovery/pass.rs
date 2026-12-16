// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::dlss::lighting::pass::{compute, typed_views};
use super::super::sharpen::supports_sample_and_store;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub(super) struct Pass {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
}

pub(super) struct Held {
    _root: ID3D12RootSignature,
    _pipeline: ID3D12PipelineState,
    _heap: ID3D12DescriptorHeap,
    _textures: [ID3D12Resource; 2],
}

fn view(desc: D3D12_RESOURCE_DESC, [w, h]: [u32; 2]) -> Option<DXGI_FORMAT> {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || w == 0
        || h == 0
        || u64::from(w) > desc.Width
        || h > desc.Height
    {
        return None;
    }
    Some(match desc.Format {
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS => {
            DXGI_FORMAT_R16G16B16A16_FLOAT
        }
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS => {
            DXGI_FORMAT_R10G10B10A2_UNORM
        }
        DXGI_FORMAT_R11G11B10_FLOAT => DXGI_FORMAT_R11G11B10_FLOAT,
        _ => return None,
    })
}

impl Pass {
    pub(super) fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        let (root, pipeline) = compute(device, include_str!("resolve.hlsl"), 4, 1, 1)?;
        Ok(Self { root, pipeline })
    }

    pub(super) fn record(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        source: &ID3D12Resource,
        target: &ID3D12Resource,
        render: [u32; 2],
        upscale: [u32; 2],
    ) -> Option<Held> {
        let (src, dst) = unsafe { (source.GetDesc(), target.GetDesc()) };
        let read = view(src, render)?;
        let write = view(dst, upscale)?;
        if source == target
            || src.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
            || !dst
                .Flags
                .contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
            || !supports_sample_and_store(device, write)
        {
            return None;
        }
        let heap = typed_views(device, [source], [read], [(target, Some(write))]).ok()?;
        let words = [render[0], render[1], upscale[0], upscale[1]];
        unsafe {
            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                ..Default::default()
            }]);
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, heap.GetGPUDescriptorHandleForHeapStart());
            list.Dispatch(upscale[0].div_ceil(8), upscale[1].div_ceil(8), 1);
        }
        Some(Held {
            _root: self.root.clone(),
            _pipeline: self.pipeline.clone(),
            _heap: heap,
            _textures: [source.clone(), target.clone()],
        })
    }
}
