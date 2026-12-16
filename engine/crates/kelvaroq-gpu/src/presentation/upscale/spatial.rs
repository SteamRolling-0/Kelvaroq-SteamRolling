// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::HostList;
use crate::submission::barriers::{ACCESS_COPY_DEST, LAYOUT_COMMON};

const NIS_CONFIG: &str = include_str!("nis/NIS_Config.h");

const BLOCK_WIDTH: u32 = 32;
const BLOCK_HEIGHT: u32 = 24;
const THREADS: u32 = 256;

const PHASE_COUNT: u32 = 64;
const TAPS: usize = 8;
const ROW_PITCH: u32 = 256;
const BANK_BYTES: u64 = (ROW_PITCH * PHASE_COUNT) as u64;

const PER_PASS: u32 = 4;
const VIEW_RING_SIZE: u32 = 64;

const MIP0_RANGE: [u32; 6] = [0; 6];

static DISABLED_REASON: OnceLock<String> = OnceLock::new();

fn disable_pass(why: String) {
    if DISABLED_REASON.set(why.clone()).is_ok() {
        tracing::warn!(
            "upscaler: NVIDIA Image Scaling given up for the run; the title's upscaled picture is not written \
             (Series S fallback): {why}"
        );
    }
}

pub fn given_up() -> Option<&'static str> {
    DISABLED_REASON.get().map(String::as_str)
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Config {
    detect_ratio: f32,
    detect_thres: f32,
    min_contrast_ratio: f32,
    ratio_norm: f32,
    contrast_boost: f32,
    eps: f32,
    sharp_start_y: f32,
    sharp_scale_y: f32,
    sharp_strength_min: f32,
    sharp_strength_scale: f32,
    sharp_limit_min: f32,
    sharp_limit_scale: f32,
    scale: [f32; 2],
    dst_norm: [f32; 2],
    src_norm: [f32; 2],
    input_viewport: [u32; 4],
    output_viewport: [u32; 4],
    reserved: [f32; 2],
}

const ROOT_CONSTANT_COUNT: u32 = (size_of::<Config>() / 4) as u32;
const _: () = assert!(ROOT_CONSTANT_COUNT == 28);

fn compute_constants(sharpness: f32, render: [u32; 2], input: [u32; 2], upscale: [u32; 2], output: [u32; 2], hdr: bool) -> Option<Config> {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;
    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let (detect_thres, min_contrast, max_contrast, start_y, end_y) =
        if hdr { (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5) } else { (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9) };
    let (strength_min, strength_max, limit_min, limit_max) = if hdr {
        (
            (0.4 + slider * min_scale * 1.1f32).max(0.0),
            2.2 + slider * max_scale * 1.8,
            (0.10 + slider * limit_scale * 0.28f32).max(0.06),
            0.6 + slider * limit_scale * 0.6,
        )
    } else {
        (
            (0.4 + slider * min_scale * 1.2f32).max(0.0),
            1.6 + slider * max_scale * 1.8,
            (0.14 + slider * limit_scale * 0.32f32).max(0.1),
            0.5 + slider * limit_scale * 0.6,
        )
    };
    if render.contains(&0) || upscale.contains(&0) || input.contains(&0) || output.contains(&0) {
        return None;
    }
    let scale = [render[0] as f32 / upscale[0] as f32, render[1] as f32 / upscale[1] as f32];
    if scale.iter().any(|s| !(0.5..=1.0).contains(s)) {
        return None;
    }
    Some(Config {
        detect_ratio: 2.0 * 1127.0 / 1024.0,
        detect_thres,
        min_contrast_ratio: min_contrast,
        ratio_norm: 1.0 / (max_contrast - min_contrast),
        contrast_boost: 1.0,
        eps: 1.0 / 255.0,
        sharp_start_y: start_y,
        sharp_scale_y: 1.0 / (end_y - start_y),
        sharp_strength_min: strength_min,
        sharp_strength_scale: strength_max - strength_min,
        sharp_limit_min: limit_min,
        sharp_limit_scale: limit_max - limit_min,
        scale,
        dst_norm: [1.0 / output[0] as f32, 1.0 / output[1] as f32],
        src_norm: [1.0 / input[0] as f32, 1.0 / input[1] as f32],
        input_viewport: [0, 0, render[0], render[1]],
        output_viewport: [0, 0, upscale[0], upscale[1]],
        reserved: [0.0; 2],
    })
}

fn assemble_hlsl(hdr: bool) -> String {
    let options = format!(
        "#define NIS_SCALER 1\n#define NIS_HDR_MODE {}\n#define NIS_VIEWPORT_SUPPORT 1\n#define NIS_BLOCK_WIDTH {BLOCK_WIDTH}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK_HEIGHT}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr)
    );
    options + &super::sharpen::NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", super::sharpen::NIS_SCALER, 1)
}

fn bank(config: &str, name: &str) -> Option<Vec<f32>> {
    let start = config.find(&format!("float {name}[kPhaseCount][kFilterSize] = {{"))?;
    let body = &config[start..];
    let body = &body[body.find('{')? + 1..body.find("};")?];
    let numbers: Vec<f32> = body
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|s| !s.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    (numbers.len() == PHASE_COUNT as usize * TAPS).then_some(numbers)
}

struct NisScaler {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipelines: [OnceLock<Option<ID3D12PipelineState>>; 2],
    banks: [ID3D12Resource; 2],
    upload: ID3D12Resource,
    uploaded: AtomicBool,
}

unsafe impl Send for NisScaler {}
unsafe impl Sync for NisScaler {}

fn ensure_scaler(host: &crate::host::Host) -> Option<&'static NisScaler> {
    static SCALER: OnceLock<Option<NisScaler>> = OnceLock::new();
    SCALER.get_or_init(|| NisScaler::new(host).map_err(disable_pass).ok()).as_ref()
}

impl NisScaler {
    fn new(host: &crate::host::Host) -> Result<NisScaler, String> {
        let device = &host.device;
        let banks = [bank(NIS_CONFIG, "coef_scale"), bank(NIS_CONFIG, "coef_usm")];
        let [Some(scale), Some(usm)] = banks else {
            return Err("NIS_Config.h holds no coef_scale or coef_usm of 64 x 8 numbers".to_owned());
        };
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 3, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1, 3)];
        let params = [
            crate::host::root_param_constants(0, ROOT_CONSTANT_COUNT),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = crate::pipeline::sampler_order::layer_linear_clamp(D3D12_SHADER_VISIBILITY_ALL);
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let bank_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: (TAPS / 4) as u64,
            Height: PHASE_COUNT,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let texture = || {
            let mut made: Option<ID3D12Resource> = None;
            unsafe {
                device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &bank_desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)
            }
            .map_err(|e| format!("a filter bank's texture ({e})"))?;
            let made = made.ok_or("a filter bank's texture (none made)")?;
            crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Sharpen, &heap, &made);
            Ok::<_, String>(made)
        };
        let banks = [texture()?, texture()?];
        let (upload, data) = host
            .upload_buffer(crate::memory::host_pools::Pool::Upload, 2 * BANK_BYTES)
            .ok_or("the filter banks' upload buffer")?;
        for (i, numbers) in [scale, usm].iter().enumerate() {
            for (phase, row) in numbers.chunks_exact(TAPS).enumerate() {
                unsafe {
                    let at = data.add(i * BANK_BYTES as usize + phase * ROW_PITCH as usize).cast::<f32>();
                    std::ptr::copy_nonoverlapping(row.as_ptr(), at, TAPS);
                }
            }
        }
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature ({e})"))?;
            let blob = blob.ok_or("its root signature (no blob)")?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes).map_err(|e| format!("its root signature ({e})"))?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEW_RING_SIZE,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| format!("its heap ({e})"))?;
            Ok(NisScaler {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                pipelines: [OnceLock::new(), OnceLock::new()],
                banks,
                upload,
                uploaded: AtomicBool::new(false),
            })
        }
    }

    fn select_pipeline(&self, device: &ID3D12Device, hdr: bool) -> Option<&ID3D12PipelineState> {
        self.pipelines[usize::from(hdr)]
            .get_or_init(|| self.build_pipeline(device, hdr).map_err(|e| disable_pass(format!("its pipeline, HDR {hdr} ({e})"))).ok())
            .as_ref()
    }

    fn build_pipeline(&self, device: &ID3D12Device, hdr: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let code = crate::host::compile(&assemble_hlsl(hdr), s!("main"), s!("cs_5_1"))?;
        unsafe {
            crate::diag::start_memory::watch(crate::diag::start_memory::Made::Own, || "the spatial upscaler's pipeline".to_owned(), || device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            }))
        }
    }

    fn record_bank_upload(&self, list: &ID3D12GraphicsCommandList) {
        let around: Vec<_> =
            self.banks.iter().map(|b| crate::submission::barriers::around(b, MIP0_RANGE, LAYOUT_COMMON, ACCESS_COPY_DEST)).collect();
        let there: Vec<_> = around.iter().map(|[t, _]| *t).collect();
        let back: Vec<_> = around.iter().map(|[_, b]| *b).collect();
        crate::submission::barriers::record_textures(list, &there);
        for (i, bank) in self.banks.iter().enumerate() {
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: unsafe { std::mem::transmute_copy(bank) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: unsafe { std::mem::transmute_copy(&self.upload) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: i as u64 * BANK_BYTES,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                            Width: (TAPS / 4) as u32,
                            Height: PHASE_COUNT,
                            Depth: 1,
                            RowPitch: ROW_PITCH,
                        },
                    },
                },
            };
            unsafe { list.CopyTextureRegion(&dst, 0, 0, 0, &src, None) };
        }
        crate::submission::barriers::record_textures(list, &back);
    }
}

fn typed(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => DXGI_FORMAT_B8G8R8A8_UNORM,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        f => f,
    }
}

pub(crate) fn record(
    list: &HostList,
    state: &mut crate::submission::draw::State,
    color: &ID3D12Resource,
    output: &ID3D12Resource,
    render: [u32; 2],
    upscale: [u32; 2],
    hdr: bool,
) -> bool {
    if DISABLED_REASON.get().is_some() {
        return false;
    }
    let _native = list.list.native_section();
    let Some(host) = crate::host::host() else { return false };
    let Some(pass) = ensure_scaler(host) else { return false };
    let Some(pipeline) = pass.select_pipeline(&host.device, hdr) else { return false };
    let (cdesc, odesc) = unsafe { (color.GetDesc(), output.GetDesc()) };
    let plain = |d: &D3D12_RESOURCE_DESC| d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.SampleDesc.Count == 1;
    if !plain(&cdesc) || !plain(&odesc) {
        disable_pass(format!("the colour or the output is no plain 2D texture ({cdesc:?}, {odesc:?})"));
        return false;
    }
    let (cformat, oformat) = (typed(cdesc.Format), typed(odesc.Format));
    if !super::sharpen::supports_sample_and_store(&host.device, oformat) {
        disable_pass(format!("the output's format {} cannot be sampled and stored by shaders on this host", oformat.0));
        return false;
    }
    let input = [cdesc.Width as u32, cdesc.Height];
    let out = [odesc.Width as u32, odesc.Height];
    let render = [render[0].min(input[0]), render[1].min(input[1])];
    let upscale = [upscale[0].min(out[0]), upscale[1].min(out[1])];
    let strength = super::sharpen::strength();
    let Some(constants) = compute_constants(strength, render, input, upscale, out, hdr) else {
        disable_pass(format!(
            "a render size of {}x{} for an output of {}x{}: NIS scales each side by 1 to 2",
            render[0], render[1], upscale[0], upscale[1]
        ));
        return false;
    };
    static FIRST_LINE: AtomicBool = AtomicBool::new(false);
    if !FIRST_LINE.swap(true, Relaxed) {
        tracing::info!(
            render = format_args!("{}x{}", render[0], render[1]),
            output = format_args!("{}x{}", upscale[0], upscale[1]),
            colour_format = cformat.0,
            output_format = oformat.0,
            mode = if hdr { "linear HDR" } else { "SDR" },
            strength,
            "upscaler: Series S fallback: NVIDIA Image Scaling scales the title's picture in place of its FidelityFX upscaler"
        );
    }
    let slot = pass.next.fetch_add(1, Relaxed) % (VIEW_RING_SIZE / PER_PASS) * PER_PASS;
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    let read = |format| D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: oformat,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    crate::diag::card_time::own(list, "layer: NIS scaling of the title's picture (Series S fallback)");
    let marker = crate::diag::gpu_markers::enter_in(list, "NIS scaling");
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "NIS scaling (ours): the title's colour scaled into its output (Series S fallback)".to_owned());
    let l = &list.list;
    if !pass.uploaded.swap(true, Relaxed) {
        pass.record_bank_upload(l);
    }
    unsafe {
        host.device.CreateShaderResourceView(color, Some(&read(cformat)), cpu(0));
        crate::diag::view_targets::record_descriptor_write(cpu(0), Some(color), "as NIS's view of the title's colour");
        for (i, bank) in pass.banks.iter().enumerate() {
            host.device.CreateShaderResourceView(bank, Some(&read(DXGI_FORMAT_R32G32B32A32_FLOAT)), cpu(1 + i as u32));
        }
        host.device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&write), cpu(3));
        crate::diag::view_targets::record_descriptor_write(cpu(3), Some(output), "as NIS's view of the title's upscaled picture");
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(pipeline);
        l.SetComputeRoot32BitConstants(0, ROOT_CONSTANT_COUNT, (&raw const constants).cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(upscale[0].div_ceil(BLOCK_WIDTH), upscale[1].div_ceil(BLOCK_HEIGHT), 1);
    }
    crate::diag::gpu_markers::exit_in(list, marker);
    state.after_foreign(list);
    true
}
