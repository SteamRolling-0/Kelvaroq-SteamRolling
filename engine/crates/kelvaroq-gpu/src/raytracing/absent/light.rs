// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_UINT};
use windows::core::s;

use crate::host::HostList;
use crate::submission::barriers::{ACCESS_UNORDERED_ACCESS, GlobalBarrier, SYNC_COMPUTE_SHADING};

const RING: u32 = 64;

const GROUP: u32 = 8;

const SOURCE: &str = r"
cbuffer Light : register(b0) { uint word; uint width; uint height; };
RWTexture2D<uint> image : register(u0);
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID)
{
    if (at.x < width && at.y < height)
        image[at.xy] = word;
}
";

struct Pass {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
}

unsafe impl Send for Pass {}
unsafe impl Sync for Pass {}

static RECORDED: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn left(why: &str) {
    if LEFT.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(
            why,
            "uniform light: the title's resolve left as it was (said once)"
        );
    }
}

fn pass() -> Option<&'static Pass> {
    static PASS: OnceLock<Option<Pass>> = OnceLock::new();
    PASS.get_or_init(|| {
        let device = &crate::host::host()?.device;
        make(device)
            .inspect_err(|e| tracing::warn!(error = %e, "uniform light: no pass"))
            .ok()
    })
    .as_ref()
}

fn make(device: &ID3D12Device) -> windows::core::Result<Pass> {
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
        NumDescriptors: 1,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: 0,
    };
    let table = D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &range,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let root = crate::host::root_signature_from_params(
        device,
        &[crate::host::root_param_constants(0, 3), table],
    )?;
    let code = crate::host::compile(SOURCE, s!("main"), s!("cs_5_1"))?;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    unsafe {
        let pipeline = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: code.as_ptr().cast(),
                BytecodeLength: code.len(),
            },
            ..Default::default()
        })?;
        let views: ID3D12DescriptorHeap =
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: RING,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
        crate::host::name(&views, || "uniform light views".into());
        Ok(Pass {
            cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
            gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
            step: device.GetDescriptorHandleIncrementSize(kind),
            views,
            root,
            pipeline,
            next: AtomicU32::new(0),
        })
    }
}

pub(crate) fn writable(desc: &D3D12_RESOURCE_DESC) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && matches!(desc.Format, DXGI_FORMAT_R32_UINT | DXGI_FORMAT_R32_TYPELESS)
        && desc.SampleDesc.Count == 1
        && desc.DepthOrArraySize == 1
        && desc.Width > 0
        && desc.Width <= u64::from(u32::MAX)
        && desc.Height > 0
        && desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 != 0
}

pub(crate) fn record(list: &HostList, images: &[ID3D12Resource], word: u32) -> bool {
    let images: Vec<(&ID3D12Resource, D3D12_RESOURCE_DESC)> = images
        .iter()
        .map(|i| (i, unsafe { i.GetDesc() }))
        .filter(|(_, d)| writable(d))
        .collect();
    if images.is_empty() {
        left("the image is not a 2D texture of 32-bit words open to unordered access");
        return false;
    }
    let Some(pass) = pass() else {
        left("no pass");
        return false;
    };
    let Some(host) = crate::host::host() else {
        return false;
    };
    list.list7.global_barrier(GlobalBarrier {
        sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING],
        access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS],
    });
    let _native = list.list.native_section();
    let l: &ID3D12GraphicsCommandList = &list.list;
    for (image, desc) in &images {
        encode(&host.device, l, pass, image, desc, word);
        list.keep(*image);
    }
    list.keep(&pass.views);
    if RECORDED.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            word = format_args!("{word:#010x}"),
            "uniform light: first pass recorded"
        );
    }
    true
}

fn encode(
    device: &ID3D12Device,
    l: &ID3D12GraphicsCommandList,
    pass: &Pass,
    image: &ID3D12Resource,
    desc: &D3D12_RESOURCE_DESC,
    word: u32,
) {
    let slot = pass.next.fetch_add(1, Ordering::Relaxed) % RING;
    let cpu = D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: pass.cpu + (slot * pass.step) as usize,
    };
    let gpu = D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: pass.gpu + u64::from(slot * pass.step),
    };
    let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_R32_UINT,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV {
                MipSlice: 0,
                PlaneSlice: 0,
            },
        },
    };
    let (width, height) = (desc.Width as u32, desc.Height);
    let constants = [word, width, height];
    unsafe {
        device.CreateUnorderedAccessView(image, None::<&ID3D12Resource>, Some(&view), cpu);
        crate::diag::view_targets::record_descriptor_write(
            cpu,
            Some(image),
            "as the uniform light's image",
        );
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.pipeline);
        l.SetComputeRoot32BitConstants(0, 3, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, gpu);
        l.Dispatch(width.div_ceil(GROUP), height.div_ceil(GROUP), 1);
    }
}
