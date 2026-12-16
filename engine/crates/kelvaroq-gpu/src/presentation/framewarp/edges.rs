// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

const RING: u32 = 64;
const PER_SET: u32 = 3;
const GROUP: u32 = 8;
const CONSTANTS: u32 = 4;

const SOURCE: &str = include_str!("edges.hlsl");

pub(crate) struct Passes {
    root: ID3D12RootSignature,
    pad: ID3D12PipelineState,
    restore: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
}

unsafe impl Send for Passes {}
unsafe impl Sync for Passes {}

pub(crate) fn passes(device: &ID3D12Device) -> Result<&'static Passes, &'static str> {
    static PASSES: OnceLock<Result<Passes, String>> = OnceLock::new();
    PASSES
        .get_or_init(|| {
            let made = Passes::new(device)
                .map_err(|e| format!("Frame Warp's passes could not be made ({e})"));
            if let Err(why) = &made {
                tracing::warn!("frame warp: {why}");
            }
            made
        })
        .as_ref()
        .map_err(String::as_str)
}

impl Passes {
    fn new(device: &ID3D12Device) -> windows::core::Result<Passes> {
        use windows::core::s;
        let pad = crate::host::compile(SOURCE, s!("pad"), s!("cs_5_1"))?;
        let restore = crate::host::compile(SOURCE, s!("restore"), s!("cs_5_1"))?;
        let program = |code: &[u8]| D3D12_COMPUTE_PIPELINE_STATE_DESC {
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.as_ptr().cast(),
                BytecodeLength: code.len(),
            },
            ..Default::default()
        };
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let ring = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: RING * PER_SET,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &pad)?;
            let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&ring)?;
            Ok(Passes {
                pad: device.CreateComputePipelineState(&program(&pad))?,
                restore: device.CreateComputePipelineState(&program(&restore))?,
                cpu: heap.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: heap.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                heap,
                root,
                next: AtomicU32::new(0),
            })
        }
    }

    fn views(
        &self,
        device: &ID3D12Device,
        reads: [(&ID3D12Resource, DXGI_FORMAT); 2],
        write: (&ID3D12Resource, DXGI_FORMAT),
    ) -> u64 {
        let set = self.next.fetch_add(1, Relaxed) % RING * PER_SET;
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + ((set + at) * self.step) as usize,
        };
        for (at, (texture, format)) in reads.into_iter().enumerate() {
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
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
            unsafe { device.CreateShaderResourceView(texture, Some(&view), cpu(at as u32)) };
        }
        let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: write.1,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV {
                    MipSlice: 0,
                    PlaneSlice: 0,
                },
            },
        };
        unsafe {
            device.CreateUnorderedAccessView(write.0, None::<&ID3D12Resource>, Some(&view), cpu(2))
        };
        self.gpu + u64::from(set * self.step)
    }

    fn dispatch(
        &self,
        list: &ID3D12GraphicsCommandList,
        pipeline: &ID3D12PipelineState,
        table: u64,
        constants: [u32; 4],
        groups: [u32; 2],
    ) {
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(pipeline);
            list.SetComputeRoot32BitConstants(0, CONSTANTS, constants.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table });
            list.Dispatch(groups[0].div_ceil(GROUP), groups[1].div_ceil(GROUP), 1);
        }
    }

    pub(crate) fn pad(
        &self,
        on: &On<'_>,
        source: &ID3D12Resource,
        target: &ID3D12Resource,
        frame: Frame,
        margin: u32,
    ) {
        let format = frame.format;
        let [w, h] = frame.size;
        let table = self.views(
            on.device,
            [(source, format), (source, format)],
            (target, format),
        );
        self.dispatch(
            on.list,
            &self.pad,
            table,
            [w, h, margin, 0],
            [w + 2 * margin, h + 2 * margin],
        );
    }

    pub(crate) fn restore(
        &self,
        on: &On<'_>,
        bare: &ID3D12Resource,
        presented: &ID3D12Resource,
        warped: &ID3D12Resource,
        frame: Frame,
    ) {
        let format = frame.format;
        let table = self.views(
            on.device,
            [(bare, format), (presented, format)],
            (warped, format),
        );
        self.dispatch(
            on.list,
            &self.restore,
            table,
            [frame.size[0], frame.size[1], 0, 0],
            frame.size,
        );
    }
}

pub(crate) struct On<'a> {
    pub(crate) device: &'a ID3D12Device,
    pub(crate) list: &'a ID3D12GraphicsCommandList,
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) size: [u32; 2],
    pub(crate) format: DXGI_FORMAT,
}

pub(crate) fn margin_for(reach: f64, fov: f64, aspect: f64, width: u32) -> u32 {
    let pixels = super::camera::shift_pixels(reach, fov, aspect, width);
    ((pixels.ceil() as u32).saturating_add(8))
        .next_multiple_of(16)
        .min(width / 4)
}
