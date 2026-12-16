// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::submission::barriers::{
    ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS, SYNC_ALL,
    TextureBarrier, WHOLE, record_textures,
};
use windows::core::s;

const WORDS: u32 = 22;
const HISTORY: DXGI_FORMAT = DXGI_FORMAT_R32G32_FLOAT;
const COLOR: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
const READ: u32 = 6;
const COMPUTE: u32 = 0x80;

pub(super) struct Pass {
    pub size: [u32; 2],
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    color: ID3D12Resource,
    history: [ID3D12Resource; 2],
    next: usize,
    tables: [Option<Views>; 2],
}

struct Views {
    inputs: [ID3D12Resource; 3],
    heap: ID3D12DescriptorHeap,
}

pub(super) fn pipeline(
    device: &ID3D12Device,
) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    compute(device, include_str!("../lighting.hlsl"), WORDS, 4, 2)
}

pub(in crate::presentation::upscale) fn compute(
    device: &ID3D12Device,
    source: &str,
    words: u32,
    reads: u32,
    writes: u32,
) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    let range = |kind, count, offset| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: count,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: offset,
    };
    let ranges = [
        range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, reads, 0),
        range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, writes, reads),
    ];
    let table = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 2,
                pDescriptorRanges: ranges.as_ptr(),
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let root = crate::host::root_signature_from_params(
        device,
        &[crate::host::root_param_constants(0, words), table],
    )?;
    let code = crate::host::compile(source, s!("main"), s!("cs_5_1"))?;
    let pso = unsafe {
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.as_ptr().cast(),
                BytecodeLength: code.len(),
            },
            ..Default::default()
        })?
    };
    Ok((root, pso))
}

pub(in crate::presentation::upscale) fn texture(
    device: &ID3D12Device,
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> windows::core::Result<ID3D12Resource> {
    let heap = default_heap();
    let resource = allocate(
        device,
        size,
        format,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    )?;
    crate::memory::host_pools::committed(
        crate::memory::host_pools::Pool::Sharpen,
        &heap,
        &resource,
    );
    Ok(resource)
}

fn default_heap() -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    }
}

pub(in crate::presentation::upscale) fn allocate(
    device: &ID3D12Device,
    size: [u32; 2],
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> windows::core::Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: flags,
        ..Default::default()
    };
    let mut resource: Option<ID3D12Resource> = None;
    unsafe {
        device.CreateCommittedResource(
            &default_heap(),
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut resource,
        )?;
    }
    resource.ok_or_else(windows::core::Error::empty)
}

pub(in crate::presentation::upscale) fn barrier(
    texture: &ID3D12Resource,
    writing: bool,
) -> TextureBarrier {
    let read = (SYNC_ALL, ACCESS_SHADER_RESOURCE, READ);
    let write = (COMPUTE, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS);
    let (a, b) = if writing {
        (read, write)
    } else {
        (write, read)
    };
    TextureBarrier {
        sync: [a.0, b.0],
        access: [a.1, b.1],
        layout: [a.2, b.2],
        resource: texture.as_raw(),
        sub: WHOLE,
        flags: 0,
    }
}

pub(in crate::presentation::upscale) fn views<const R: usize, const W: usize>(
    device: &ID3D12Device,
    sources: [&ID3D12Resource; R],
    formats: [DXGI_FORMAT; R],
    outputs: [&ID3D12Resource; W],
) -> windows::core::Result<ID3D12DescriptorHeap> {
    typed_views(device, sources, formats, outputs.map(|t| (t, None)))
}

pub(in crate::presentation::upscale) fn typed_views<const R: usize, const W: usize>(
    device: &ID3D12Device,
    sources: [&ID3D12Resource; R],
    formats: [DXGI_FORMAT; R],
    outputs: [(&ID3D12Resource, Option<DXGI_FORMAT>); W],
) -> windows::core::Result<ID3D12DescriptorHeap> {
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    unsafe {
        let heap: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: (R + W) as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
        let step = device.GetDescriptorHandleIncrementSize(kind) as usize;
        let cpu = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * step,
        };
        for (i, t) in sources.iter().enumerate() {
            let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: formats[i],
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            };
            device.CreateShaderResourceView(*t, Some(&srv), cpu(i));
        }
        for (i, (t, format)) in outputs.into_iter().enumerate() {
            let view = format.map(|format| D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                ..Default::default()
            });
            device.CreateUnorderedAccessView(
                t,
                None::<&ID3D12Resource>,
                view.as_ref().map(std::ptr::from_ref),
                cpu(R + i),
            );
        }
        Ok(heap)
    }
}

pub(super) fn constants(
    size: [u32; 2],
    delta: Option<[f32; 2]>,
    projection: Option<history::Reprojection>,
) -> [u32; WORDS as usize] {
    let mut words = [0; WORDS as usize];
    words[..2].copy_from_slice(&size);
    if let Some(delta) = delta {
        words[2] = 1;
        words[4..6].copy_from_slice(&delta.map(f32::to_bits));
        if let Some(p) = projection {
            words[3] = 1;
            words[6..8].copy_from_slice(&p.jitter.map(f32::to_bits));
            for (dst, row) in words[8..20].chunks_exact_mut(4).zip(p.rows) {
                dst.copy_from_slice(&row.map(f32::to_bits));
            }
            words[20..].copy_from_slice(&p.depth.map(f32::to_bits));
        }
    }
    words
}

impl Pass {
    pub(super) fn new(size: [u32; 2]) -> windows::core::Result<Self> {
        let device = &crate::host::host()
            .ok_or_else(windows::core::Error::empty)?
            .device;
        let (root, pipeline) = pipeline(device)?;
        Ok(Self {
            size,
            root,
            pipeline,
            color: texture(device, size, COLOR)?,
            history: [
                texture(device, size, HISTORY)?,
                texture(device, size, HISTORY)?,
            ],
            next: 0,
            tables: [None, None],
        })
    }

    pub(super) fn record(
        &mut self,
        list: &HostList,
        inputs: [&ID3D12Resource; 3],
        delta: Option<[f32; 2]>,
        projection: Option<history::Reprojection>,
    ) -> windows::core::Result<*mut c_void> {
        let slot = self.next;
        let writes = [&self.color, &self.history[slot]];
        let table = &mut self.tables[slot];
        if table.as_ref().is_none_or(|v| v.inputs.each_ref() != inputs) {
            let device = &crate::host::host()
                .ok_or_else(windows::core::Error::empty)?
                .device;
            let [c, d, v] = view_formats(inputs.map(|r| unsafe { r.GetDesc() }), self.size)
                .ok_or_else(windows::core::Error::empty)?;
            let heap = views(
                device,
                [inputs[0], inputs[1], inputs[2], &self.history[1 - slot]],
                [c, d, v, HISTORY],
                writes,
            )?;
            *table = Some(Views {
                inputs: inputs.map(Clone::clone),
                heap,
            });
        }
        let heap = &table.as_ref().ok_or_else(windows::core::Error::empty)?.heap;
        let words = constants(self.size, delta, projection);
        let _native = list.list.native_section();
        crate::diag::card_time::own(list, "layer: DLSS lighting filter");
        let l = &list.list;
        record_textures(l, &writes.map(|t| barrier(t, true)));
        unsafe {
            l.SetDescriptorHeaps(&[Some(heap.clone())]);
            l.SetComputeRootSignature(&self.root);
            l.SetPipelineState(&self.pipeline);
            l.SetComputeRoot32BitConstants(0, WORDS, words.as_ptr().cast(), 0);
            l.SetComputeRootDescriptorTable(1, heap.GetGPUDescriptorHandleForHeapStart());
            l.Dispatch(self.size[0].div_ceil(8), self.size[1].div_ceil(8), 1);
        }
        record_textures(l, &writes.map(|t| barrier(t, false)));
        list.keep(heap);
        list.keep(&self.root);
        list.keep(&self.pipeline);
        list.keep(&self.color);
        for t in &self.history {
            list.keep(t);
        }
        self.next = 1 - slot;
        crate::diag::card_time::own(list, "layer: DLSS upscaling");
        Ok(self.color.as_raw())
    }
}
