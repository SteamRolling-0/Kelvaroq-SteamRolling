// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::CString;

use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{IUnknown, Interface, PCSTR, Param};

use super::HostShader;
use super::StaticSampler;
use super::bitcode::{Attr, Term};
use super::container::SigElement;
use super::shader::{DIRECT_CBV_SPACE, Shader};
use crate::dxbc::{Container, FourCC};
use crate::native::HwStage;

pub struct Host {
    pub device: ID3D12Device,
}

fn text(e: windows::core::Error) -> String {
    e.message()
}

impl Host {
    pub fn new() -> Result<Self, String> {
        Self::with_warp(std::env::var_os("KELVAROQ_WARP").is_some_and(|v| v == "1"))
    }

    pub fn with_warp(warp: bool) -> Result<Self, String> {
        if std::env::var_os("KELVAROQ_D3D12_DEBUG").is_some() {
            enable_debug_layer();
        }
        let device = if warp { warp_device()? } else { default_device()? };
        let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
        unsafe {
            device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32)
        }
        .map_err(text)?;
        if model.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0 {
            return Err(format!("the device supports SM {:#x} only", model.HighestShaderModel.0));
        }
        Ok(Host { device })
    }

    pub fn root_signature(&self, vs: &HostShader, ps: &HostShader) -> Result<ID3D12RootSignature, String> {
        self.root_signature_for(&[(vs, D3D12_SHADER_VISIBILITY_VERTEX), (ps, D3D12_SHADER_VISIBILITY_PIXEL)])
    }

    pub fn root_signature_for(&self, stages: &[(&HostShader, D3D12_SHADER_VISIBILITY)]) -> Result<ID3D12RootSignature, String> {
        let graphics = stages.iter().any(|&(_, visibility)| visibility != D3D12_SHADER_VISIBILITY_ALL);
        let mut parameters = Vec::new();
        if graphics && super::user_data_dynamic_row() {
            parameters.push(root_constants(super::ZERO_WORD_SPACE, 1, D3D12_SHADER_VISIBILITY_ALL));
        }
        for &(shader, visibility) in stages {
            parameters.push(root_constants(super::USER_DATA_SPACE, shader.user_data_dwords().max(1), visibility));
        }
        let mut views: Vec<(u8, RootView)> = stages
            .iter()
            .flat_map(|(s, _)| {
                let cbvs = s.root_cbvs.iter().map(|&slot| (slot, RootView::Cbv));
                let srvs = s.root_srvs.iter().map(|&slot| (slot, RootView::Srv));
                cbvs.chain(srvs).chain(s.root_uavs.iter().map(|&slot| (slot, RootView::Uav)))
            })
            .collect();
        views.sort_unstable();
        views.dedup();
        parameters.extend(views.into_iter().map(|(slot, view)| view.parameter(slot)));
        for &(shader, visibility) in stages {
            for register in 0..shader.direct_cbvs.len() as u32 {
                parameters.push(D3D12_ROOT_PARAMETER1 {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
                    Anonymous: D3D12_ROOT_PARAMETER1_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                            ShaderRegister: register,
                            RegisterSpace: DIRECT_CBV_SPACE,
                            Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
                        },
                    },
                    ShaderVisibility: visibility,
                });
            }
        }
        let samplers: Vec<D3D12_STATIC_SAMPLER_DESC> = stages
            .iter()
            .flat_map(|&(s, visibility)| s.static_samplers.iter().zip(0..).map(move |(d, n)| static_sampler(d, n, visibility)))
            .collect();
        let desc = versioned_desc(&parameters, &samplers);
        let mut blob: Option<ID3DBlob> = None;
        unsafe { D3D12SerializeVersionedRootSignature(&desc, &mut blob, None) }.map_err(text)?;
        let blob = blob.ok_or("no root signature blob")?;
        let bytes = unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) };
        unsafe { self.device.CreateRootSignature(0, bytes) }.map_err(text)
    }

    pub fn compute_pipeline(&self, cs: &HostShader) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
        let root = self.root_signature_for(&[(cs, D3D12_SHADER_VISIBILITY_ALL)])?;
        let pipeline = self.compute_pipeline_with(&root, &cs.dxil)?;
        Ok((root, pipeline))
    }

    pub fn compute_pipeline_with(&self, root: &ID3D12RootSignature, cs: &[u8]) -> Result<ID3D12PipelineState, String> {
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: borrowed(root),
            CS: bytecode(cs),
            ..Default::default()
        };
        let made = {
            let _zone = kelvaroq_tracy::zone!("pipeline: create (compute)");
            unsafe { self.device.CreateComputePipelineState(&desc) }
        };
        made.map_err(|e| self.with_stored_messages(text(e)))
    }

    pub fn pipeline(&self, vs: &HostShader, ps: &HostShader) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
        let root = self.root_signature(vs, ps)?;
        let pipeline = self.pipeline_with(&root, &vs.dxil, &ps.dxil)?;
        Ok((root, pipeline))
    }

    pub fn pipeline_with(&self, root: &ID3D12RootSignature, vs: &[u8], ps: &[u8]) -> Result<ID3D12PipelineState, String> {
        let inputs = signature_in(vs, FourCC::ISG1)?;
        let outputs = signature_in(ps, FourCC::OSG1)?;
        let attributes: Vec<&SigElement> = inputs.iter().filter(|e| e.kind == 0).collect();
        let names: Vec<CString> = attributes.iter().map(|e| CString::new(e.name.as_str()).unwrap_or_default()).collect();
        let layout: Vec<D3D12_INPUT_ELEMENT_DESC> = attributes
            .iter()
            .zip(&names)
            .map(|(e, name)| D3D12_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(name.as_ptr().cast()),
                SemanticIndex: e.index,
                Format: format_of(e.comp, e.cols),
                InputSlot: 0,
                AlignedByteOffset: D3D12_APPEND_ALIGNED_ELEMENT,
                InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            })
            .collect();
        let written = Written::of(&outputs);
        let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: borrowed(root),
            VS: bytecode(vs),
            PS: bytecode(ps),
            BlendState: blend(),
            SampleMask: D3D12_DEFAULT_SAMPLE_MASK,
            RasterizerState: rasterizer(),
            DepthStencilState: written.depth_stencil,
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: if layout.is_empty() { std::ptr::null() } else { layout.as_ptr() },
                NumElements: layout.len() as u32,
            },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: written.targets.NumRenderTargets,
            RTVFormats: written.targets.RTFormats,
            DSVFormat: written.depth_format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let _zone = kelvaroq_tracy::zone!("pipeline: create (graphics)");
        unsafe { self.device.CreateGraphicsPipelineState(&desc) }.map_err(text)
    }

    pub fn mesh_pipeline(&self, ms: &HostShader, ps: &HostShader) -> Result<(ID3D12RootSignature, ID3D12PipelineState), String> {
        let root = self.root_signature_for(&[(ms, D3D12_SHADER_VISIBILITY_MESH), (ps, D3D12_SHADER_VISIBILITY_PIXEL)])?;
        let pipeline = self.mesh_pipeline_with(&root, &ms.dxil, &ps.dxil)?;
        Ok((root, pipeline))
    }

    pub fn mesh_pipeline_with(&self, root: &ID3D12RootSignature, ms: &[u8], ps: &[u8]) -> Result<ID3D12PipelineState, String> {
        let written = Written::of(&signature_in(ps, FourCC::OSG1)?);
        let mut stream = MeshStream {
            root: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, bytecode(ms)),
            ps: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, bytecode(ps)),
            blend: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, blend()),
            sample_mask: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, D3D12_DEFAULT_SAMPLE_MASK),
            rasterizer: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, rasterizer()),
            depth_stencil: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, written.depth_stencil),
            targets: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, written.targets),
            depth_format: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, written.depth_format),
            samples: Subobject::new(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }),
        };
        let device: ID3D12Device2 = self.device.cast().map_err(text)?;
        let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
            SizeInBytes: size_of::<MeshStream>(),
            pPipelineStateSubobjectStream: (&raw mut stream).cast(),
        };
        let _zone = kelvaroq_tracy::zone!("pipeline: create (mesh)");
        unsafe { device.CreatePipelineState(&desc) }.map_err(text)
    }

    fn with_stored_messages(&self, mut failure: String) -> String {
        let Ok(queue) = self.device.cast::<ID3D12InfoQueue>() else {
            return failure;
        };
        unsafe {
            for index in 0..queue.GetNumStoredMessages() {
                let mut len = 0usize;
                if queue.GetMessage(index, None, &mut len).is_err() || len == 0 {
                    continue;
                }
                let mut buffer = vec![0u64; len.div_ceil(8)];
                let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if queue.GetMessage(index, Some(message), &mut len).is_err() || (*message).pDescription.is_null() {
                    continue;
                }
                let description = std::slice::from_raw_parts((*message).pDescription, (*message).DescriptionByteLength);
                let description = description.strip_suffix(&[0]).unwrap_or(description);
                failure.push_str(" | ");
                failure.push_str(&String::from_utf8_lossy(description));
            }
            queue.ClearStoredMessages();
        }
        failure
    }
}

fn enable_debug_layer() {
    let mut debug: Option<ID3D12Debug> = None;
    if unsafe { D3D12GetDebugInterface(&mut debug) }.is_ok()
        && let Some(debug) = debug
    {
        unsafe { debug.EnableDebugLayer() };
    }
}

fn device_on<P: Param<IUnknown>>(adapter: P) -> Result<ID3D12Device, String> {
    let mut device: Option<ID3D12Device> = None;
    unsafe { D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_12_0, &mut device) }.map_err(text)?;
    device.ok_or_else(|| "no device".to_owned())
}

fn warp_device() -> Result<ID3D12Device, String> {
    let adapter: IDXGIAdapter = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(text)?;
        factory.EnumWarpAdapter().map_err(text)?
    };
    device_on(&adapter)
}

fn default_device() -> Result<ID3D12Device, String> {
    let device = device_on(None::<&IUnknown>)?;
    if is_software(&device) {
        return Err("the default device is the software adapter".into());
    }
    Ok(device)
}

fn is_software(device: &ID3D12Device) -> bool {
    let described = || unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid())?;
        adapter.GetDesc1()
    };
    described().is_ok_and(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || (d.VendorId == 0x1414 && d.DeviceId == 0x8C))
}

fn signature_in(container: &[u8], tag: FourCC) -> Result<Vec<SigElement>, String> {
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    match c.part(tag) {
        Some(part) => super::signature(part.data).map_err(|e| e.to_string()),
        None => Ok(Vec::new()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RootView {
    Cbv,
    Srv,
    Uav,
}

impl RootView {
    fn parameter(self, slot: u8) -> D3D12_ROOT_PARAMETER1 {
        let kind = match self {
            RootView::Cbv => D3D12_ROOT_PARAMETER_TYPE_CBV,
            RootView::Srv => D3D12_ROOT_PARAMETER_TYPE_SRV,
            RootView::Uav => D3D12_ROOT_PARAMETER_TYPE_UAV,
        };
        D3D12_ROOT_PARAMETER1 {
            ParameterType: kind,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                    ShaderRegister: u32::from(slot),
                    RegisterSpace: super::ROOT_CBV_SPACE,
                    Flags: D3D12_ROOT_DESCRIPTOR_FLAG_NONE,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        }
    }
}

const ROOT_FLAGS: D3D12_ROOT_SIGNATURE_FLAGS = D3D12_ROOT_SIGNATURE_FLAGS(
    D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT.0
        | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED.0
        | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED.0,
);

fn versioned_desc(
    parameters: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
) -> D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
    let mut layout = D3D12_ROOT_SIGNATURE_DESC1 { Flags: ROOT_FLAGS, ..Default::default() };
    (layout.pStaticSamplers, layout.NumStaticSamplers) = (samplers.as_ptr(), samplers.len() as u32);
    (layout.pParameters, layout.NumParameters) = (parameters.as_ptr(), parameters.len() as u32);
    D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 { Desc_1_1: layout },
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
    }
}

fn root_constants(space: u32, dwords: u32, visibility: D3D12_SHADER_VISIBILITY) -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: space, Num32BitValues: dwords },
        },
        ShaderVisibility: visibility,
    }
}

fn static_sampler(s: &StaticSampler, register: u32, visibility: D3D12_SHADER_VISIBILITY) -> D3D12_STATIC_SAMPLER_DESC {
    let [u, v, w] = s.address.map(|mode| D3D12_TEXTURE_ADDRESS_MODE(mode as i32));
    let (border, comparison) = (D3D12_STATIC_BORDER_COLOR(s.border as i32), D3D12_COMPARISON_FUNC(s.comparison as i32));
    D3D12_STATIC_SAMPLER_DESC {
        ShaderRegister: register,
        ShaderVisibility: visibility,
        RegisterSpace: super::SAMPLER_SPACE,
        AddressU: u,
        AddressV: v,
        AddressW: w,
        BorderColor: border,
        Filter: D3D12_FILTER(s.filter as i32),
        MaxAnisotropy: s.max_anisotropy,
        MinLOD: s.min_lod,
        MaxLOD: s.max_lod,
        MipLODBias: s.mip_lod_bias,
        ComparisonFunc: comparison,
    }
}

fn borrowed(root: &ID3D12RootSignature) -> std::mem::ManuallyDrop<Option<ID3D12RootSignature>> {
    unsafe { std::mem::transmute_copy(root) }
}

fn bytecode(code: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() }
}

fn format_of(comp: u8, cols: u8) -> DXGI_FORMAT {
    const FLOAT: [DXGI_FORMAT; 4] =
        [DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT];
    const SINT: [DXGI_FORMAT; 4] =
        [DXGI_FORMAT_R32_SINT, DXGI_FORMAT_R32G32_SINT, DXGI_FORMAT_R32G32B32_SINT, DXGI_FORMAT_R32G32B32A32_SINT];
    const UINT: [DXGI_FORMAT; 4] =
        [DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32_UINT, DXGI_FORMAT_R32G32B32_UINT, DXGI_FORMAT_R32G32B32A32_UINT];
    let formats = match comp {
        9 => &FLOAT,
        4 => &SINT,
        _ => &UINT,
    };
    formats[usize::from(cols.clamp(1, 4)) - 1]
}

fn blend() -> D3D12_BLEND_DESC {
    let (kept, dropped, added) = (D3D12_BLEND_ONE, D3D12_BLEND_ZERO, D3D12_BLEND_OP_ADD);
    let each = D3D12_RENDER_TARGET_BLEND_DESC {
        RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
        SrcBlend: kept,
        SrcBlendAlpha: kept,
        DestBlend: dropped,
        DestBlendAlpha: dropped,
        BlendOp: added,
        BlendOpAlpha: added,
        LogicOp: D3D12_LOGIC_OP_NOOP,
        ..Default::default()
    };
    D3D12_BLEND_DESC { RenderTarget: [each; 8], AlphaToCoverageEnable: false.into(), IndependentBlendEnable: false.into() }
}

fn rasterizer() -> D3D12_RASTERIZER_DESC {
    D3D12_RASTERIZER_DESC {
        FillMode: D3D12_FILL_MODE_SOLID,
        CullMode: D3D12_CULL_MODE_NONE,
        DepthClipEnable: true.into(),
        ..Default::default()
    }
}

struct Written {
    targets: D3D12_RT_FORMAT_ARRAY,
    depth_format: DXGI_FORMAT,
    depth_stencil: D3D12_DEPTH_STENCIL_DESC,
}

impl Written {
    fn of(outputs: &[SigElement]) -> Self {
        let mut targets = D3D12_RT_FORMAT_ARRAY { RTFormats: [DXGI_FORMAT_UNKNOWN; 8], NumRenderTargets: 0 };
        for target in outputs.iter().filter(|o| o.kind == 16) {
            let n = target.row.unwrap_or(0);
            if let Some(format) = targets.RTFormats.get_mut(n as usize) {
                *format = format_of(target.comp, 4);
            }
            targets.NumRenderTargets = targets.NumRenderTargets.max(n + 1);
        }
        let depth = outputs.iter().any(|o| (17..=19).contains(&o.kind));
        let stencil = outputs.iter().any(|o| o.kind == 20);
        let depth_format = match (depth, stencil) {
            (_, true) => DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
            (true, false) => DXGI_FORMAT_D32_FLOAT,
            (false, false) => DXGI_FORMAT_UNKNOWN,
        };
        let face = D3D12_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D12_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
            StencilPassOp: D3D12_STENCIL_OP_KEEP,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        };
        let depth_stencil = D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: depth.into(),
            DepthWriteMask: if depth { D3D12_DEPTH_WRITE_MASK_ALL } else { D3D12_DEPTH_WRITE_MASK_ZERO },
            DepthFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            StencilEnable: stencil.into(),
            StencilReadMask: D3D12_DEFAULT_STENCIL_READ_MASK as u8,
            StencilWriteMask: D3D12_DEFAULT_STENCIL_WRITE_MASK as u8,
            FrontFace: face,
            BackFace: face,
        };
        Written { targets, depth_format, depth_stencil }
    }
}

#[repr(C, align(8))]
struct Subobject<T> {
    kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE,
    content: T,
}

impl<T> Subobject<T> {
    fn new(kind: D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, content: T) -> Self {
        Subobject { kind, content }
    }
}

#[repr(C)]
struct MeshStream {
    root: Subobject<*mut std::ffi::c_void>,
    ms: Subobject<D3D12_SHADER_BYTECODE>,
    ps: Subobject<D3D12_SHADER_BYTECODE>,
    blend: Subobject<D3D12_BLEND_DESC>,
    sample_mask: Subobject<u32>,
    rasterizer: Subobject<D3D12_RASTERIZER_DESC>,
    depth_stencil: Subobject<D3D12_DEPTH_STENCIL_DESC>,
    targets: Subobject<D3D12_RT_FORMAT_ARRAY>,
    depth_format: Subobject<DXGI_FORMAT>,
    samples: Subobject<DXGI_SAMPLE_DESC>,
}

const STORE_OUTPUT: u32 = 5;

pub fn stub_ps() -> HostShader {
    let target = SigElement {
        name: "SV_Target".into(),
        index: 0,
        kind: 16,
        comp: 9,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 0xF,
        half: false,
    };
    partner(false, vec![target])
}

pub fn stub_vs(ps: &HostShader) -> Result<HostShader, String> {
    let mut outputs: Vec<SigElement> =
        signature_in(&ps.dxil, FourCC::ISG1)?.into_iter().filter(|e| matches!(e.kind, 0 | 3 | 6 | 7)).collect();
    if !outputs.iter().any(|e| e.kind == 3) {
        let row = outputs.iter().filter_map(|e| e.row).map(|row| row + 1).max().unwrap_or(0);
        outputs.push(SigElement {
            name: "SV_Position".into(),
            index: 0,
            kind: 3,
            comp: 9,
            interp: 4,
            row: Some(row),
            col: 0,
            cols: 4,
            usage: 0,
            half: false,
        });
    }
    Ok(partner(true, outputs))
}

fn partner(vertex: bool, mut outputs: Vec<SigElement>) -> HostShader {
    let mut s = Shader::new(!vertex);
    let block = s.entry;
    for (id, output) in outputs.iter_mut().enumerate() {
        let name = if output.comp == 9 { "storeOutput.f32" } else { "storeOutput.i32" };
        for col in 0..output.cols {
            let id = s.m.i32(id as u32);
            let row = s.m.i32(0);
            let col = s.m.i8(col);
            let zero = if output.comp == 9 { s.m.f32(0) } else { s.m.i32(0) };
            s.op(block, name, Attr::NoUnwind, s.t.void, STORE_OUTPUT, &[id, row, col, zero]);
        }
        output.usage = ((1u32 << output.cols) - 1) as u8;
    }
    s.outputs = outputs;
    s.m.terminate(block, Term::Ret);
    HostShader {
        stage: if vertex { HwStage::Vs } else { HwStage::Ps },
        dxil: s.finish(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0, 0],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        direct_cbvs: Vec::new(),
    }
}

#[cfg(test)]
mod contract_tests;
