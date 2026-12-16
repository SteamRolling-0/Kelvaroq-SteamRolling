// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Result, s};

use crate::host;
use crate::submission::barriers::{
    ACCESS_UNORDERED_ACCESS, GlobalBarrier, SYNC_COMPUTE_SHADING, record_global,
};

pub(super) const MAX_SIDE: u32 = 8192;
const CELL: u32 = 32;
const GRID_SIDE: u32 = MAX_SIDE.div_ceil(CELL) + 1;
const ORDER: GlobalBarrier = GlobalBarrier {
    sync: [SYNC_COMPUTE_SHADING; 2],
    access: [ACCESS_UNORDERED_ACCESS; 2],
};

#[derive(Clone, Copy)]
pub(super) struct Bindings {
    pub size: [u32; 2],
    pub offset: u32,
    pub parameters: D3D12_GPU_DESCRIPTOR_HANDLE,
    pub depth: D3D12_GPU_DESCRIPTOR_HANDLE,
    pub diffuse: D3D12_GPU_DESCRIPTOR_HANDLE,
}

pub(super) struct Pass {
    root: ID3D12RootSignature,
    measure: ID3D12PipelineState,
    limit: ID3D12PipelineState,
    grid: ID3D12Resource,
}

impl Pass {
    pub(super) fn new(device: &ID3D12Device) -> Result<Self> {
        let range = |kind, register| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            BaseShaderRegister: register,
            NumDescriptors: 1,
            ..Default::default()
        };
        let table = |range: &D3D12_DESCRIPTOR_RANGE| D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: range,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let parameters = range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0);
        let depth = range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 1);
        let diffuse = range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 0);
        let root = host::root_signature_from_params(
            device,
            &[
                host::root_param_constants(0, 4),
                table(&parameters),
                table(&depth),
                table(&diffuse),
                host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
            ],
        )?;
        let pipeline = |entry| -> Result<ID3D12PipelineState> {
            let code = host::compile(include_str!("limit.hlsl"), entry, s!("cs_5_1"))?;
            unsafe {
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
            }
        };
        let measure = pipeline(s!("measure"))?;
        let limit = pipeline(s!("limit"))?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = crate::memory::alias_pool::buffer_desc(u64::from(GRID_SIDE * GRID_SIDE) * 4);
        let mut grid = None;
        unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                None,
                &mut grid,
            )?;
        }
        Ok(Self {
            root,
            measure,
            limit,
            grid: grid.ok_or_else(windows::core::Error::empty)?,
        })
    }

    pub(super) fn record(&self, list: &ID3D12GraphicsCommandList7, input: Bindings) {
        let [w, h] = input.size;
        let words = [w, h, input.offset, CELL];
        record_global(list, ORDER);
        unsafe {
            list.SetComputeRootSignature(&self.root);
            list.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, input.parameters);
            list.SetComputeRootDescriptorTable(2, input.depth);
            list.SetComputeRootDescriptorTable(3, input.diffuse);
            list.SetComputeRootUnorderedAccessView(4, self.grid.GetGPUVirtualAddress());
            list.SetPipelineState(&self.measure);
            list.Dispatch(w.div_ceil(CELL) + 1, h.div_ceil(CELL) + 1, 1);
            record_global(list, ORDER);
            list.SetPipelineState(&self.limit);
            list.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);
        }
        record_global(list, ORDER);
    }
}
