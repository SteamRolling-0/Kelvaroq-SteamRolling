// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::host::HostList;
use crate::submission::barriers::{ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS, SYNC_ALL, TextureBarrier};

pub(super) const SOURCE: &str = include_str!("guides.hlsl");

pub(super) const CONSTANT_WORDS: u32 = 16;
const VIEWS: u32 = 6;
const RING: u32 = 64;
const GROUP: u32 = 8;

const LAYOUT_SHADER_RESOURCE: u32 = 6;
const SYNC_COMPUTE_SHADING: u32 = 0x80;
const NON_PIXEL_SHADER_RESOURCE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(0x40);
const GUIDE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

const SRGB_VIEW: u32 = 1;
const NORMALS_IN_VIEW: u32 = 2;
pub(super) const REGENERATION: u32 = 4;
pub(super) const UNWRITTEN_NEUTRAL: u32 = 8;

pub(crate) struct Sources {
    pub(crate) textures: [Arc<crate::textures::resource::HostTexture>; 3],
}

struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    guides: ID3D12PipelineState,
    show: OnceLock<Option<ID3D12PipelineState>>,
}

unsafe impl Send for Pass {}
unsafe impl Sync for Pass {}

fn pass() -> Result<&'static Pass, String> {
    static PASS: OnceLock<Result<Pass, String>> = OnceLock::new();
    PASS.get_or_init(make_pass).as_ref().map_err(Clone::clone)
}

fn make_pass() -> Result<Pass, String> {
    let host = crate::host::host().ok_or("no host device")?;
    let device = &host.device;
    let root = root_signature(device)?;
    let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
    let views: ID3D12DescriptorHeap = unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: RING * VIEWS,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })
    }
    .map_err(|e| format!("its view heap ({e})"))?;
    let guides = pipeline(device, &root, false)?;
    let (cpu, gpu, step) = unsafe {
        (views.GetCPUDescriptorHandleForHeapStart().ptr, views.GetGPUDescriptorHandleForHeapStart().ptr, device.GetDescriptorHandleIncrementSize(kind))
    };
    tracing::info!("Reconstruction guides: pass created");
    Ok(Pass { views, cpu, gpu, step, next: AtomicU32::new(0), root, guides, show: OnceLock::new() })
}

pub(super) fn root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature, String> {
    let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: 3,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: at,
    };
    let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 3)];
    let params = [
        crate::host::root_param_constants(0, CONSTANT_WORDS),
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: ranges.len() as u32, pDescriptorRanges: ranges.as_ptr() },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: params.len() as u32,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    unsafe {
        let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).map_err(|e| format!("its root signature ({e})"))?;
        let blob = blob.ok_or("its root signature (no blob)")?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes).map_err(|e| format!("its root signature ({e})"))
    }
}

pub(super) fn pipeline(device: &ID3D12Device, root: &ID3D12RootSignature, show: bool) -> Result<ID3D12PipelineState, String> {
    use windows::core::s;
    let source = if show { format!("#define SHOW 1\n{SOURCE}") } else { SOURCE.to_owned() };
    let code = crate::host::compile(&source, s!("main"), s!("cs_5_1")).map_err(|e| format!("its shader ({e})"))?;
    unsafe {
        crate::diag::start_memory::watch(
            crate::diag::start_memory::Made::Own,
            || "Reconstruction guides pipeline".to_owned(),
            || {
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
            },
        )
    }
    .map_err(|e| format!("its pipeline ({e})"))
}

struct Guides {
    textures: [ID3D12Resource; 3],
    size: [u32; 2],
    render: [u32; 2],
}

unsafe impl Send for Guides {}

static GUIDES: Mutex<Option<Guides>> = Mutex::new(None);

pub(super) fn prepare(render: [u32; 2]) -> Result<(), String> {
    pass()?;
    textures_for(render)?;
    Ok(())
}

fn textures_for(render: [u32; 2]) -> Result<[ID3D12Resource; 3], String> {
    let mut guides = GUIDES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(g) = guides.as_ref()
        && g.size[0] >= render[0]
        && g.size[1] >= render[1]
    {
        return Ok(g.textures.clone());
    }
    let host = crate::host::host().ok_or("no host device")?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: u64::from(render[0]),
        Height: render[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: GUIDE_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let make = || -> Result<ID3D12Resource, String> {
        let mut made: Option<ID3D12Resource> = None;
        unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, NON_PIXEL_SHADER_RESOURCE, None, &mut made) }
            .map_err(|e| format!("a guide of {}x{} ({e})", render[0], render[1]))?;
        let made = made.ok_or("a guide (none made)")?;
        crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Sharpen, &heap, &made);
        Ok(made)
    };
    let textures = [make()?, make()?, make()?];
    tracing::info!(
        size = format_args!("{}x{}", render[0], render[1]),
        mb = (u64::from(render[0]) * u64::from(render[1]) * 8 * 3) >> 20,
        "Reconstruction guides: diffuse and specular albedo, normals and roughness"
    );
    *guides = Some(Guides { textures: textures.clone(), size: render, render: [0, 0] });
    Ok(textures)
}

pub(super) fn kept(render: [u32; 2]) -> bool {
    GUIDES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|g| g.render == render)
}

pub(super) fn last(list: &HostList, render: [u32; 2]) -> Option<[*mut c_void; 3]> {
    let guides = GUIDES.lock().unwrap_or_else(|e| e.into_inner());
    let g = guides.as_ref().filter(|g| g.render == render)?;
    for t in &g.textures {
        list.keep(t);
    }
    Some(g.textures.each_ref().map(|t| t.as_raw()))
}

fn normals_in_view() -> bool {
    static VIEW: OnceLock<bool> = OnceLock::new();
    *VIEW.get_or_init(|| {
        let view = std::env::var("KELVAROQ_DLSS_RR_NORMALS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("view"));
        if view {
            tracing::info!("DLSS Ray Reconstruction: the G-buffer's normals taken in view space (KELVAROQ_DLSS_RR_NORMALS=view)");
        }
        view
    })
}

pub(super) fn read_format(format: u32, srgb: bool) -> Option<(u32, bool)> {
    const TYPELESS: u32 = 27;
    const UNORM: u32 = 28;
    const UNORM_SRGB: u32 = 29;
    match format {
        TYPELESS if srgb => Some((UNORM_SRGB, true)),
        TYPELESS | UNORM => Some((UNORM, false)),
        UNORM_SRGB => Some((UNORM_SRGB, true)),
        _ => None,
    }
}

fn unwritten_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = unwritten_by(std::env::var("KELVAROQ_RR_UNWRITTEN").ok().as_deref());
        tracing::info!(on, "DLSS Ray Reconstruction: neutral guides where no geometry wrote (KELVAROQ_RR_UNWRITTEN)");
        on
    })
}

pub(super) fn unwritten_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) fn constants(render: [u32; 2], m: &super::Matrices, srgb: bool, view: bool) -> [u32; CONSTANT_WORDS as usize] {
    let f = f32::to_bits;
    let flags = (u32::from(srgb) * SRGB_VIEW) | (u32::from(view) * NORMALS_IN_VIEW);
    [
        render[0],
        render[1],
        flags,
        0,
        f(m.right[0]),
        f(m.right[1]),
        f(m.right[2]),
        f(2.0 / render[0].max(1) as f32),
        f(m.up[0]),
        f(m.up[1]),
        f(m.up[2]),
        f(2.0 / render[1].max(1) as f32),
        f(m.forward[0]),
        f(m.forward[1]),
        f(m.forward[2]),
        0,
    ]
}

fn guide_barrier(texture: &ID3D12Resource, to_write: bool) -> TextureBarrier {
    let rest = (SYNC_ALL, ACCESS_SHADER_RESOURCE, LAYOUT_SHADER_RESOURCE);
    let write = (SYNC_COMPUTE_SHADING, ACCESS_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS);
    let (from, to) = if to_write { (rest, write) } else { (write, rest) };
    TextureBarrier {
        sync: [from.0, to.0],
        access: [from.1, to.1],
        layout: [from.2, to.2],
        resource: texture.as_raw(),
        sub: crate::submission::barriers::WHOLE,
        flags: 0,
    }
}

fn reads(sources: &Sources) -> Result<(Vec<D3D12_SHADER_RESOURCE_VIEW_DESC>, bool), String> {
    let mut srgb = false;
    let mut reads = Vec::with_capacity(3);
    for (i, source) in sources.textures.iter().enumerate() {
        let format = unsafe { source.texture.GetDesc() }.Format.0 as u32;
        let (view, decodes) = read_format(format, i == 0).ok_or_else(|| format!("target {i} of the G-buffer is of format {format}"))?;
        srgb |= i == 0 && decodes;
        reads.push(D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT(view as i32),
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() } },
        });
    }
    Ok((reads, srgb))
}

pub(super) fn record(
    list: &HostList,
    state: &mut crate::submission::draw::State,
    sources: &Sources,
    render: [u32; 2],
    m: &super::Matrices,
    regeneration: bool,
) -> Result<[ID3D12Resource; 3], String> {
    pass()?;
    let guides = textures_for(render)?;
    reads(sources)?;
    let _native = list.list.native_section();
    crate::diag::card_time::own(list, if regeneration { "layer: FSR guides" } else { "layer: DLSS Ray Reconstruction's guides" });
    let l: &ID3D12GraphicsCommandList = &list.list;
    record_on(l, sources, render, m, regeneration, &guides)?;
    for g in &guides {
        list.keep(g);
    }
    state.after_foreign(list);
    if let Some(g) = GUIDES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        g.render = render;
    }
    Ok(guides)
}

pub(super) fn reserve(list: &HostList, render: [u32; 2]) -> Result<[ID3D12Resource; 3], String> {
    pass()?;
    let guides = textures_for(render)?;
    for g in &guides {
        list.keep(g);
    }
    if let Some(g) = GUIDES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        g.render = render;
    }
    Ok(guides)
}

pub(super) fn record_on(
    l: &ID3D12GraphicsCommandList,
    sources: &Sources,
    render: [u32; 2],
    m: &super::Matrices,
    regeneration: bool,
    guides: &[ID3D12Resource; 3],
) -> Result<(), String> {
    let pass = pass()?;
    let host = crate::host::host().ok_or("no host device")?;
    let (reads, srgb) = reads(sources)?;
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: GUIDE_FORMAT,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let mut constants = constants(render, m, srgb, !regeneration && normals_in_view());
    if regeneration {
        constants[2] |= REGENERATION;
    } else if unwritten_on() {
        constants[2] |= UNWRITTEN_NEUTRAL;
    }
    let slot = pass.next.fetch_add(1, Relaxed) % RING * VIEWS;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    unsafe {
        for (i, (source, read)) in sources.textures.iter().zip(&reads).enumerate() {
            host.device.CreateShaderResourceView(&source.texture, Some(read), cpu(i as u32));
        }
        for (i, guide) in guides.iter().enumerate() {
            host.device.CreateUnorderedAccessView(guide, None::<&ID3D12Resource>, Some(&write), cpu(3 + i as u32));
        }
        crate::submission::barriers::record_textures(l, &guides.each_ref().map(|g| guide_barrier(g, true)));
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(&pass.guides);
        l.SetComputeRoot32BitConstants(0, CONSTANT_WORDS, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(render[0].div_ceil(GROUP), render[1].div_ceil(GROUP), 1);
        crate::submission::barriers::record_textures(l, &guides.each_ref().map(|g| guide_barrier(g, false)));
    }
    Ok(())
}

fn shown() -> Option<u32> {
    static SHOWN: OnceLock<Option<u32>> = OnceLock::new();
    *SHOWN.get_or_init(|| {
        let value = std::env::var("KELVAROQ_DLSS_RR_VIEW").ok()?;
        let which = match value.trim().to_ascii_lowercase().as_str() {
            "diffuse" => 0,
            "specular" => 1,
            "normals" => 2,
            "roughness" => 3,
            _ => {
                tracing::warn!(value, "DLSS Ray Reconstruction: KELVAROQ_DLSS_RR_VIEW is none of diffuse, specular, normals, roughness");
                return None;
            }
        };
        tracing::info!(guide = value.trim(), "DLSS Ray Reconstruction: a guide shown over the picture (KELVAROQ_DLSS_RR_VIEW)");
        Some(which)
    })
}

pub(crate) fn show(list: &HostList, state: &mut crate::submission::draw::State, output: *mut c_void, render: [u32; 2], upscale: [u32; 2]) {
    let Some(which) = shown() else { return };
    let (Ok(pass), Some(host)) = (pass(), crate::host::host()) else { return };
    let Some(pipeline) = pass.show.get_or_init(|| pipeline(&host.device, &pass.root, true).inspect_err(|e| tracing::warn!("DLSS Ray Reconstruction: no guide view: {e}")).ok()).as_ref()
    else {
        return;
    };
    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&output) }) else { return };
    let guides = {
        let guides = GUIDES.lock().unwrap_or_else(|e| e.into_inner());
        let Some(g) = guides.as_ref() else { return };
        g.textures.clone()
    };
    let format = unsafe { output.GetDesc() }.Format;
    if !super::super::sharpen::supports_sample_and_store(&host.device, format) {
        return;
    }
    let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: GUIDE_FORMAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() } },
    };
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let f = f32::to_bits;
    let mut constants = [0u32; CONSTANT_WORDS as usize];
    constants[0] = upscale[0];
    constants[1] = upscale[1];
    constants[2] = which << 8;
    constants[7] = f(render[0] as f32 / upscale[0].max(1) as f32);
    constants[11] = f(render[1] as f32 / upscale[1].max(1) as f32);
    let slot = pass.next.fetch_add(1, Relaxed) % RING * VIEWS;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    let _native = list.list.native_section();
    let l = &list.list;
    unsafe {
        for (i, guide) in guides.iter().enumerate() {
            host.device.CreateShaderResourceView(guide, Some(&read), cpu(i as u32));
        }
        host.device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&write), cpu(3));
        let after_writes = TextureBarrier {
            sync: [SYNC_ALL, SYNC_COMPUTE_SHADING],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS],
            layout: [LAYOUT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS],
            resource: output.as_raw(),
            sub: crate::submission::barriers::WHOLE,
            flags: 0,
        };
        crate::submission::barriers::record_textures(l, &[after_writes]);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(pipeline);
        l.SetComputeRoot32BitConstants(0, CONSTANT_WORDS, constants.as_ptr().cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(upscale[0].div_ceil(GROUP), upscale[1].div_ceil(GROUP), 1);
    }
    for g in &guides {
        list.keep(g);
    }
    state.after_foreign(list);
}
