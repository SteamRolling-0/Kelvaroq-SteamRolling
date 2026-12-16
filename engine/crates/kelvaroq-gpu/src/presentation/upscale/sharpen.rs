// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::host::HostList;
use crate::presentation::upscale::dlss;
use crate::submission::barriers::{
    ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS,
};

mod cas;

static STRENGTH_BITS: AtomicU32 = AtomicU32::new(0);

pub fn ask(strength: f64) {
    let s = if strength.is_finite() {
        strength.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    STRENGTH_BITS.store(s.to_bits(), Relaxed);
}

pub fn strength() -> f32 {
    f32::from_bits(STRENGTH_BITS.load(Relaxed))
}

pub const SWITCH: &str = "KELVAROQ_SHARPEN_MODE";

pub const WORDS: [&str; 2] = ["nis", "cas"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sharpener {
    #[default]
    Nis,
    Cas,
}

impl Sharpener {
    pub const ALL: [Sharpener; 2] = [Sharpener::Nis, Sharpener::Cas];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn word(self) -> &'static str {
        WORDS[self.index()]
    }

    pub fn of_word(word: &str) -> Option<Sharpener> {
        Sharpener::ALL
            .into_iter()
            .find(|s| s.word().eq_ignore_ascii_case(word.trim()))
    }

    fn name(self) -> &'static str {
        match self {
            Sharpener::Nis => "NVIDIA Image Scaling",
            Sharpener::Cas => "AMD FidelityFX CAS",
        }
    }

    fn of_index(i: u8) -> Sharpener {
        Sharpener::ALL
            .get(usize::from(i))
            .copied()
            .unwrap_or_default()
    }
}

fn forced_of(value: Option<&str>) -> Option<Sharpener> {
    let value = value?.trim();
    if value == "0" {
        return Some(Sharpener::Nis);
    }
    Sharpener::of_word(value)
}

pub fn forced() -> Option<Sharpener> {
    static FORCED: OnceLock<Option<Sharpener>> = OnceLock::new();
    *FORCED.get_or_init(|| {
        let value = std::env::var(SWITCH).ok().filter(|v| !v.trim().is_empty());
        let forced = forced_of(value.as_deref());
        match (&value, forced) {
            (Some(v), None) => {
                tracing::warn!("sharpening: {SWITCH}={v} is none of nis, cas or 0; the file's sharpener is used");
            }
            (_, Some(s)) => tracing::info!(sharpener = s.word(), "sharpening: DLSS's sharpener fixed by {SWITCH}"),
            _ => {}
        }
        forced
    })
}

static SETTING: AtomicU8 = AtomicU8::new(0);

pub fn set(sharpener: Sharpener) {
    let before = Sharpener::of_index(SETTING.swap(sharpener.index() as u8, Relaxed));
    if before == sharpener {
        return;
    }
    match forced() {
        Some(fixed) => tracing::info!(
            asked = sharpener.word(),
            kept = fixed.word(),
            "sharpening: {SWITCH} fixes DLSS's sharpener; the file's choice waits"
        ),
        None => tracing::info!(
            sharpener = sharpener.word(),
            "sharpening: DLSS's sharpener from the next frame"
        ),
    }
}

pub fn setting() -> Sharpener {
    Sharpener::of_index(SETTING.load(Relaxed))
}

pub fn wanted() -> Sharpener {
    forced().unwrap_or_else(setting)
}

fn pass_for(by: u32, strength: f32, wanted: Sharpener) -> Option<Sharpener> {
    if strength.is_nan() || strength <= 0.0 {
        return None;
    }
    match by {
        dlss::DLSS => Some(wanted),
        dlss::XESS => Some(Sharpener::Nis),
        _ => None,
    }
}

pub(super) const NIS_MAIN: &str = include_str!("nis/NIS_Main.hlsl");
pub(super) const NIS_SCALER: &str = include_str!("nis/NIS_Scaler.h");

const BLOCK: u32 = 32;
const THREADS: u32 = 128;

const VIEW_RING_SIZE: u32 = 64;

const MIP0_RANGE: [u32; 6] = [0; 6];

static DISABLED: OnceLock<(Sharpener, String)> = OnceLock::new();
static DLSS_FRAME: AtomicU64 = AtomicU64::new(0);
static HDR: AtomicBool = AtomicBool::new(false);
static RECORDED_PASSES: AtomicU64 = AtomicU64::new(0);
static COPIES_CREATED: AtomicU64 = AtomicU64::new(0);

pub(in crate::presentation) fn recorded() -> u64 {
    RECORDED_PASSES.load(Relaxed)
}

fn disable_pass(sharpener: Sharpener, why: String) {
    if DISABLED.set((sharpener, why.clone())).is_ok() {
        tracing::warn!(
            "sharpening: {} given up for the run; DLSS's picture is not sharpened: {why}",
            sharpener.name()
        );
    }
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

type Words = [u32; ROOT_CONSTANT_COUNT as usize];

impl Config {
    fn words(&self) -> Words {
        unsafe { std::mem::transmute::<Config, Words>(*self) }
    }
}

fn compute_constants(sharpness: f32, width: u32, height: u32, hdr: bool) -> Config {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;
    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 {
        (1.25, 1.25, 1.25)
    } else {
        (1.75, 1.0, 1.0)
    };
    let (detect_thres, min_contrast, max_contrast, start_y, end_y) = if hdr {
        (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5)
    } else {
        (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9)
    };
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
    let norm = [1.0 / width as f32, 1.0 / height as f32];
    Config {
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
        scale: [1.0, 1.0],
        dst_norm: norm,
        src_norm: norm,
        input_viewport: [0, 0, width, height],
        output_viewport: [0, 0, width, height],
        reserved: [0.0; 2],
    }
}

fn assemble_hlsl(hdr: bool) -> String {
    let options = format!(
        "#define NIS_SCALER 0\n#define NIS_HDR_MODE {}\n#define NIS_CLAMP_OUTPUT {}\n#define NIS_BLOCK_WIDTH {BLOCK}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr),
        u8::from(!hdr)
    );
    options + &NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", NIS_SCALER, 1)
}

fn shader_source(sharpener: Sharpener, hdr: bool) -> String {
    match sharpener {
        Sharpener::Nis => assemble_hlsl(hdr),
        Sharpener::Cas => cas::source(hdr),
    }
}

fn constants_for(
    sharpener: Sharpener,
    strength: f32,
    width: u32,
    height: u32,
    hdr: bool,
) -> (Words, u32) {
    match sharpener {
        Sharpener::Nis => (
            compute_constants(strength, width, height, hdr).words(),
            BLOCK,
        ),
        Sharpener::Cas => (cas::setup(strength, width, height), cas::TILE),
    }
}

struct SharpenPass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    next: AtomicU32,
    root: ID3D12RootSignature,
    pipelines: [OnceLock<Option<ID3D12PipelineState>>; 4],
    copy: Mutex<Option<ID3D12Resource>>,
}

unsafe impl Send for SharpenPass {}
unsafe impl Sync for SharpenPass {}

fn ensure_sharpener(device: &ID3D12Device, sharpener: Sharpener) -> Option<&'static SharpenPass> {
    static SHARPENER: OnceLock<Option<SharpenPass>> = OnceLock::new();
    SHARPENER
        .get_or_init(|| {
            SharpenPass::new(device)
                .map_err(|e| disable_pass(sharpener, format!("its heap or root signature ({e})")))
                .ok()
        })
        .as_ref()
}

struct Prepared<'a> {
    pipeline: &'a ID3D12PipelineState,
    copy: ID3D12Resource,
    desc: D3D12_RESOURCE_DESC,
    constants: Words,
    tile: u32,
}

impl SharpenPass {
    fn new(device: &ID3D12Device) -> windows::core::Result<SharpenPass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1),
        ];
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
        let sampler =
            crate::pipeline::sampler_order::layer_linear_clamp(D3D12_SHADER_VISIBILITY_ALL);
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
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
                    NumDescriptors: VIEW_RING_SIZE,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })?;
            Ok(SharpenPass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                next: AtomicU32::new(0),
                root,
                pipelines: [const { OnceLock::new() }; 4],
                copy: Mutex::new(None),
            })
        }
    }

    fn select_pipeline(
        &self,
        device: &ID3D12Device,
        sharpener: Sharpener,
        hdr: bool,
    ) -> Option<&ID3D12PipelineState> {
        self.pipelines[sharpener.index() * 2 + usize::from(hdr)]
            .get_or_init(|| {
                let made = self.build_pipeline(device, sharpener, hdr);
                made.map_err(|e| disable_pass(sharpener, format!("its pipeline, HDR {hdr} ({e})")))
                    .ok()
            })
            .as_ref()
    }

    fn build_pipeline(
        &self,
        device: &ID3D12Device,
        sharpener: Sharpener,
        hdr: bool,
    ) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let code = crate::host::compile(&shader_source(sharpener, hdr), s!("main"), s!("cs_5_1"))?;
        unsafe {
            crate::diag::start_memory::watch(
                crate::diag::start_memory::Made::Own,
                || "the sharpening pass's pipeline".to_owned(),
                || {
                    device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&self.root),
                        CS: D3D12_SHADER_BYTECODE {
                            pShaderBytecode: code.as_ptr().cast(),
                            BytecodeLength: code.len(),
                        },
                        ..Default::default()
                    })
                },
            )
        }
    }

    fn ensure_copy_texture(
        &self,
        device: &ID3D12Device,
        desc: &D3D12_RESOURCE_DESC,
        sharpener: Sharpener,
        hdr: bool,
    ) -> Option<ID3D12Resource> {
        let mut copy = self.copy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = copy.as_ref() {
            let d = unsafe { c.GetDesc() };
            if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
                return Some(c.clone());
            }
        }
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
            || desc.DepthOrArraySize != 1
            || desc.SampleDesc.Count != 1
        {
            disable_pass(
                sharpener,
                format!("the output is no plain 2D texture ({desc:?})"),
            );
            return None;
        }
        if !supports_sample_and_store(device, desc.Format) {
            disable_pass(
                sharpener,
                format!(
                    "the output's format {} cannot be sampled and stored by shaders on this host",
                    desc.Format.0
                ),
            );
            return None;
        }
        let made_desc = D3D12_RESOURCE_DESC {
            MipLevels: 1,
            Alignment: 0,
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..*desc
        };
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let result = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &made_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        };
        let made = match (result, made) {
            (Ok(()), Some(t)) => t,
            (result, _) => {
                disable_pass(
                    sharpener,
                    format!(
                        "a copy of the output ({}x{}, format {}: {result:?})",
                        desc.Width, desc.Height, desc.Format.0
                    ),
                );
                return None;
            }
        };
        crate::memory::host_pools::committed(
            crate::memory::host_pools::Pool::Sharpen,
            &heap,
            &made,
        );
        COPIES_CREATED.fetch_add(1, Relaxed);
        tracing::info!(
            size = format_args!("{}x{}", desc.Width, desc.Height),
            format = desc.Format.0,
            mode = if hdr { "linear HDR" } else { "SDR" },
            strength = strength(),
            "sharpening: {} on DLSS's picture; a copy of the output made for its size and format",
            sharpener.name()
        );
        *copy = Some(made.clone());
        Some(made)
    }

    fn prepare(
        &self,
        device: &ID3D12Device,
        sharpener: Sharpener,
        hdr: bool,
        strength: f32,
        output: &ID3D12Resource,
    ) -> Option<Prepared<'_>> {
        let pipeline = self.select_pipeline(device, sharpener, hdr)?;
        let desc = unsafe { output.GetDesc() };
        let copy = self.ensure_copy_texture(device, &desc, sharpener, hdr)?;
        let (constants, tile) =
            constants_for(sharpener, strength, desc.Width as u32, desc.Height, hdr);
        Some(Prepared {
            pipeline,
            copy,
            desc,
            constants,
            tile,
        })
    }

    fn encode(
        &self,
        device: &ID3D12Device,
        l: &ID3D12GraphicsCommandList,
        output: &ID3D12Resource,
        p: &Prepared<'_>,
    ) {
        let slot = self.next.fetch_add(1, Relaxed) % (VIEW_RING_SIZE / 2) * 2;
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + ((slot + at) * self.step) as usize,
        };
        let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: p.desc.Format,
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
        let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: p.desc.Format,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV {
                    MipSlice: 0,
                    PlaneSlice: 0,
                },
            },
        };
        let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        let copy = &p.copy;
        let [output_there, output_back] = crate::submission::barriers::around(
            output,
            MIP0_RANGE,
            LAYOUT_UNORDERED_ACCESS,
            ACCESS_COPY_SOURCE,
        );
        let [copy_there, copy_back] =
            crate::submission::barriers::around(copy, MIP0_RANGE, LAYOUT_COMMON, ACCESS_COPY_DEST);
        let (width, height) = (p.desc.Width as u32, p.desc.Height);
        unsafe {
            device.CreateShaderResourceView(copy, Some(&read), cpu(0));
            crate::diag::view_targets::record_descriptor_write(
                cpu(0),
                Some(copy),
                "as the sharpener's view of its copy of the upscaled picture",
            );
            device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&write), cpu(1));
            crate::diag::view_targets::record_descriptor_write(
                cpu(1),
                Some(output),
                "as the sharpener's view of the upscaled picture",
            );
            crate::submission::barriers::record_textures(l, &[output_there, copy_there]);
            l.CopyTextureRegion(&location(copy), 0, 0, 0, &location(output), None);
            crate::submission::barriers::record_textures(l, &[output_back, copy_back]);
            l.SetDescriptorHeaps(&[Some(self.views.clone())]);
            l.SetComputeRootSignature(&self.root);
            l.SetPipelineState(p.pipeline);
            l.SetComputeRoot32BitConstants(0, ROOT_CONSTANT_COUNT, p.constants.as_ptr().cast(), 0);
            l.SetComputeRootDescriptorTable(
                1,
                D3D12_GPU_DESCRIPTOR_HANDLE {
                    ptr: self.gpu + u64::from(slot * self.step),
                },
            );
            l.Dispatch(width.div_ceil(p.tile), height.div_ceil(p.tile), 1);
        }
    }
}

pub(crate) fn supports_sample_and_store(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            (&raw mut support).cast(),
            size_of_val(&support) as u32,
        )
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
        && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
}

pub(crate) fn record(
    list: &HostList,
    state: &mut crate::submission::draw::State,
    output: *mut c_void,
    hdr: bool,
    by: u32,
) {
    let _native = list.list.native_section();
    DLSS_FRAME.store(crate::submission::frame::current().max(1), Relaxed);
    HDR.store(hdr, Relaxed);
    let strength = strength();
    let Some(sharpener) = pass_for(by, strength, wanted()) else {
        return;
    };
    if DISABLED.get().is_some() {
        return;
    }
    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&output) }) else {
        return;
    };
    let Some(host) = crate::host::host() else {
        return;
    };
    let Some(pass) = ensure_sharpener(&host.device, sharpener) else {
        return;
    };
    let Some(prepared) = pass.prepare(&host.device, sharpener, hdr, strength, output) else {
        return;
    };
    crate::diag::card_time::own(
        list,
        match sharpener {
            Sharpener::Nis => "layer: NIS sharpening of DLSS's picture",
            Sharpener::Cas => "layer: CAS sharpening of DLSS's picture",
        },
    );
    #[cfg(feature = "diagnostics")]
    list.note_op(|| {
        format!(
            "{} sharpening (ours): DLSS's output copied, sharpened back into it",
            sharpener.name()
        )
    });
    pass.encode(&host.device, &list.list, output, &prepared);
    list.keep(&prepared.copy);
    state.after_foreign(list);
    RECORDED_PASSES.fetch_add(1, Relaxed);
}

pub fn status() -> String {
    let strength = strength();
    if strength <= 0.0 {
        return "Off.".to_owned();
    }
    if let Some((sharpener, why)) = DISABLED.get() {
        return format!("{} failed: {why}.", sharpener.name());
    }
    let upscaler = dlss::upscaler();
    match (upscaler, pass_for(upscaler, strength, wanted())) {
        (dlss::DLSS, Some(s)) if DLSS_FRAME.load(Relaxed) != 0 => {
            let mode = if HDR.load(Relaxed) {
                "linear HDR"
            } else {
                "SDR"
            };
            format!("{} on DLSS's picture ({mode}).", s.name())
        }
        (dlss::DLSS, Some(s)) => format!("{} on DLSS's picture.", s.name()),
        (dlss::FSR, _) => "FSR's own sharpening (RCAS).".to_owned(),
        (dlss::XESS, Some(s)) => format!("{} on XeSS's picture.", s.name()),
        _ => "The title's own upscaler is not sharpened.".to_owned(),
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if DLSS_FRAME.load(Relaxed) == 0 {
        return;
    }
    tracing::debug!(
        "  sharpening ({} on DLSS's picture) per frame: {:.2} passes; strength {:.2}; since the start {} copies of the \
         output made{}",
        wanted().name(),
        RECORDED_PASSES.swap(0, Relaxed) as f64 / frames,
        strength(),
        COPIES_CREATED.load(Relaxed),
        DISABLED
            .get()
            .map_or(String::new(), |(_, why)| format!("; given up: {why}")),
    );
}
