// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::sync::{Mutex, Once, OnceLock};

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;

use super::sampler_table::{self, Entry, Naming, TABLE};

const SWITCH: &str = "KELVAROQ_STATIC_SAMPLER_ORDER";

const SPACE: u32 = 0x4B56;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| sampler_table::switched_on(std::env::var_os(SWITCH).as_deref()))
}

pub(crate) fn make_first(device: &ID3D12Device) -> Option<ID3D12RootSignature> {
    let made = make_table_first(device);
    shift(device);
    made
}

fn make_table_first(device: &ID3D12Device) -> Option<ID3D12RootSignature> {
    if !on() {
        tracing::info!(
            "static samplers: made where each pipeline first asks for them, blobs named as before ({SWITCH}=0; \
             unset: the table of static samplers made first, and the blobs named by it)"
        );
        return None;
    }
    match table_root_signature(device) {
        Ok(root) => {
            tracing::info!(
                samplers = TABLE.len(),
                table = sampler_table::version(),
                "static samplers: the table made first, in its order, so that a pipeline created from a blob \
                 another process compiled samples through its own; pipelines whose static samplers are all in it \
                 named with the table, one with another sampler keeps no blob ({SWITCH}=0: as before)"
            );
            Some(root)
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "static samplers: the table's root signature was refused; pipelines with static samplers keep no \
                 blob in this run"
            );
            None
        }
    }
}

fn shift(device: &ID3D12Device) {
    let Some(n) = std::env::var("KELVAROQ_STATIC_SAMPLER_SHIFT")
        .ok()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|n| (1..=64).contains(n))
    else {
        return;
    };
    let samplers: Vec<D3D12_STATIC_SAMPLER_DESC> = (0..n)
        .map(|i| {
            let bias = (1.0 + i as f32 / 8.0).to_bits();
            desc(&Entry::of([0x00, 1, 1, 1, bias, 1, 1, 0, 0, 0x4140_0000]), i, SHIFT_SPACE, D3D12_SHADER_VISIBILITY_ALL)
        })
        .collect();
    let made = serialize(&[], &samplers).and_then(|bytes| unsafe { device.CreateRootSignature::<ID3D12RootSignature>(0, &bytes) });
    match made {
        Ok(root) => {
            tracing::warn!(
                n,
                table = on(),
                "static samplers: shifted by a test's switch (KELVAROQ_STATIC_SAMPLER_SHIFT): the samplers this process \
                 makes from now on take places n further in the driver's table (the table's, made before, do not move)"
            );
            std::mem::forget(root);
        }
        Err(e) => tracing::warn!(n, error = %e, "static samplers: the test's shift was refused (KELVAROQ_STATIC_SAMPLER_SHIFT)"),
    }
}

const SHIFT_SPACE: u32 = 0x4B57;

pub(crate) fn table_root_signature(device: &ID3D12Device) -> windows::core::Result<ID3D12RootSignature> {
    let samplers: Vec<D3D12_STATIC_SAMPLER_DESC> =
        TABLE.iter().zip(0u32..).map(|(entry, register)| desc(entry, register, SPACE, D3D12_SHADER_VISIBILITY_ALL)).collect();
    let bytes = serialize(&[], &samplers)?;
    unsafe { device.CreateRootSignature(0, &bytes) }
}

pub(crate) fn desc(
    entry: &Entry,
    register: u32,
    space: u32,
    visibility: D3D12_SHADER_VISIBILITY,
) -> D3D12_STATIC_SAMPLER_DESC {
    let [u, v, w] = entry.address;
    D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER(entry.filter as i32),
        AddressU: D3D12_TEXTURE_ADDRESS_MODE(u as i32),
        AddressV: D3D12_TEXTURE_ADDRESS_MODE(v as i32),
        AddressW: D3D12_TEXTURE_ADDRESS_MODE(w as i32),
        MipLODBias: f32::from_bits(entry.mip_lod_bias),
        MaxAnisotropy: entry.max_anisotropy,
        ComparisonFunc: D3D12_COMPARISON_FUNC(entry.comparison as i32),
        BorderColor: D3D12_STATIC_BORDER_COLOR(entry.border as i32),
        MinLOD: f32::from_bits(entry.min_lod),
        MaxLOD: f32::from_bits(entry.max_lod),
        ShaderRegister: register,
        RegisterSpace: space,
        ShaderVisibility: visibility,
    }
}

pub(crate) fn layer_linear_clamp(visibility: D3D12_SHADER_VISIBILITY) -> D3D12_STATIC_SAMPLER_DESC {
    desc(&sampler_table::LINEAR_CLAMP, 0, 0, visibility)
}

pub(super) fn serialize(params: &[D3D12_ROOT_PARAMETER1], samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> windows::core::Result<Vec<u8>> {
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
            },
        },
    };
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeVersionedRootSignature(&desc, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        Ok(std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec())
    }
}

pub(crate) fn of_root(root: &[u8]) -> Option<Vec<Entry>> {
    let container = kelvaroq_shader::Container::parse(root).ok()?;
    sampler_table::in_root_part(container.part(kelvaroq_shader::FourCC::RTS0)?.data)
}

fn made_first() -> bool {
    crate::host::made().is_some_and(|h| h.static_samplers.is_some())
}

pub(crate) fn naming_of(root: &[u8]) -> Naming {
    naming_in(root, on(), made_first())
}

pub(super) fn naming_in(root: &[u8], on: bool, made_first: bool) -> Naming {
    if !on {
        return Naming::AsBefore;
    }
    let samplers = of_root(root);
    let naming = sampler_table::naming(samplers.as_deref(), true, made_first);
    if let Naming::NoBlob(outside) = &naming {
        say(outside, samplers.is_none());
    }
    naming
}

fn say(outside: &[Entry], unread: bool) {
    static SAID: Mutex<BTreeSet<Entry>> = Mutex::new(BTreeSet::new());
    static UNREAD: Once = Once::new();
    static NOT_MADE: Once = Once::new();
    if outside.is_empty() {
        let (once, why) = if unread {
            (&UNREAD, "a pipeline's root signature did not read")
        } else {
            (&NOT_MADE, "the table was not made first in this process")
        };
        once.call_once(|| tracing::warn!("static samplers: {why}: its pipelines with static samplers keep no blob"));
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    for entry in outside {
        if said.insert(*entry) {
            tracing::warn!(
                sampler = %sampler_table::line(entry),
                "static samplers: one outside the table; the pipelines with it keep no blob and are compiled at each \
                 start: its line belongs in the table (crates/kelvaroq-gpu/src/pipeline/sampler_table.rs)"
            );
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use windows::core::{Interface, s};

    fn serialize_1_0(samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> Vec<u8> {
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumStaticSamplers: samplers.len() as u32,
            pStaticSamplers: samplers.as_ptr(),
            ..Default::default()
        };
        unsafe {
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).expect("serialized");
            let blob = blob.expect("a blob");
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
        }
    }

    fn deserialized(root: &[u8]) -> Vec<Entry> {
        unsafe {
            let mut raw = std::ptr::null_mut();
            D3D12CreateVersionedRootSignatureDeserializer(
                root.as_ptr().cast(),
                root.len(),
                &ID3D12VersionedRootSignatureDeserializer::IID,
                &mut raw,
            )
            .expect("a deserializer");
            let reader = ID3D12VersionedRootSignatureDeserializer::from_raw(raw);
            let desc = reader.GetRootSignatureDescAtVersion(D3D_ROOT_SIGNATURE_VERSION_1_1).expect("its description");
            let desc = &(*desc).Anonymous.Desc_1_1;
            if desc.NumStaticSamplers == 0 {
                return Vec::new();
            }
            std::slice::from_raw_parts(desc.pStaticSamplers, desc.NumStaticSamplers as usize)
                .iter()
                .map(|s| {
                    Entry::of([
                        s.Filter.0 as u32,
                        s.AddressU.0 as u32,
                        s.AddressV.0 as u32,
                        s.AddressW.0 as u32,
                        s.MipLODBias.to_bits(),
                        s.MaxAnisotropy,
                        s.ComparisonFunc.0 as u32,
                        s.BorderColor.0 as u32,
                        s.MinLOD.to_bits(),
                        s.MaxLOD.to_bits(),
                    ])
                })
                .collect()
        }
    }

    fn as_the_host_makes_it(s: &kelvaroq_shader::emit::StaticSampler, n: u32) -> D3D12_STATIC_SAMPLER_DESC {
        D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER(s.filter as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(s.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(s.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(s.address[2] as i32),
            MipLODBias: s.mip_lod_bias,
            MaxAnisotropy: s.max_anisotropy,
            ComparisonFunc: D3D12_COMPARISON_FUNC(s.comparison as i32),
            BorderColor: D3D12_STATIC_BORDER_COLOR(s.border as i32),
            MinLOD: s.min_lod,
            MaxLOD: s.max_lod,
            ShaderRegister: n,
            RegisterSpace: kelvaroq_shader::emit::SAMPLER_SPACE,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        }
    }

    fn translated(entry: &Entry) -> kelvaroq_shader::emit::StaticSampler {
        kelvaroq_shader::emit::StaticSampler {
            filter: entry.filter,
            address: entry.address,
            mip_lod_bias: f32::from_bits(entry.mip_lod_bias),
            max_anisotropy: entry.max_anisotropy,
            comparison: entry.comparison,
            border: entry.border,
            min_lod: f32::from_bits(entry.min_lod),
            max_lod: f32::from_bits(entry.max_lod),
        }
    }

    #[test]
    fn every_title_sampler_put_as_the_host_puts_it_reads_back_as_its_entry() {
        let made: Vec<D3D12_STATIC_SAMPLER_DESC> =
            TABLE.iter().zip(0u32..).map(|(entry, n)| as_the_host_makes_it(&translated(entry), n)).collect();
        let root = serialize(&[], &made).expect("serialized");
        assert_eq!(of_root(&root), Some(TABLE.to_vec()));
        assert_eq!(deserialized(&root), TABLE.to_vec(), "as the host's own deserializer reads them");
        for (entry, made) in TABLE.iter().zip(&made) {
            let ours = desc(entry, made.ShaderRegister, made.RegisterSpace, made.ShaderVisibility);
            assert_eq!(format!("{ours:?}"), format!("{made:?}"), "{}", sampler_table::line(entry));
            assert_eq!(ours.MipLODBias.to_bits(), made.MipLODBias.to_bits());
            assert_eq!(ours.MinLOD.to_bits(), made.MinLOD.to_bits());
            assert_eq!(ours.MaxLOD.to_bits(), made.MaxLOD.to_bits());
        }
        assert_eq!(
            sampler_table::naming(of_root(&root).as_deref(), true, true),
            Naming::Table,
            "a pipeline with all of them is named with the table"
        );
    }

    #[test]
    fn the_layer_s_sampler_is_the_table_s() {
        let theirs = [D3D12_SHADER_VISIBILITY_PIXEL, D3D12_SHADER_VISIBILITY_ALL].map(layer_linear_clamp);
        for sampler in &theirs {
            let root = serialize_1_0(std::slice::from_ref(sampler));
            let read = of_root(&root).expect("it reads");
            assert_eq!(read, deserialized(&root));
            assert_eq!(read, vec![sampler_table::LINEAR_CLAMP]);
            assert!(sampler_table::place(&read[0]).is_some());
        }
        let before = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        };
        assert_eq!(format!("{before:?}"), format!("{:?}", theirs[0]));
    }

    #[test]
    fn the_table_s_root_signature_reads_back_as_the_table() {
        let samplers: Vec<D3D12_STATIC_SAMPLER_DESC> =
            TABLE.iter().zip(0u32..).map(|(entry, n)| desc(entry, n, SPACE, D3D12_SHADER_VISIBILITY_ALL)).collect();
        let root = serialize(&[], &samplers).expect("serialized");
        assert_eq!(of_root(&root), Some(TABLE.to_vec()));
        assert_eq!(deserialized(&root), TABLE.to_vec());
        let none = serialize(&[], &[]).expect("serialized");
        assert_eq!(of_root(&none), Some(Vec::new()));
        assert_eq!(sampler_table::naming(of_root(&none).as_deref(), true, true), Naming::AsBefore);
        assert_eq!(of_root(b"not a root signature"), None);
    }

    pub(in crate::pipeline) fn warp() -> ID3D12Device {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::*;
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("factory");
            let adapter: IDXGIAdapter = factory.EnumWarpAdapter().expect("WARP");
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).expect("WARP device");
            device.expect("WARP device")
        }
    }

    #[test]
    fn the_table_is_made_first_and_a_pipeline_with_static_samplers_after_it() {
        let device = warp();
        if std::env::var_os(SWITCH).is_none() {
            assert!(make_first(&device).is_some(), "on by default: the table's root signature first");
        }
        let table = table_root_signature(&device).expect("the table's root signature");
        let shadow = TABLE[24];
        assert_eq!(sampler_table::line(&shadow), "95 3 3 3 0 1 4 0 0 41400000", "the linear comparison sampler");
        let samplers = [
            as_the_host_makes_it(&translated(&shadow), 0),
            as_the_host_makes_it(&translated(&sampler_table::LINEAR_CLAMP), 1),
        ]
        .map(|s| D3D12_STATIC_SAMPLER_DESC { ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL, ..s });
        let ranges = [
            D3D12_DESCRIPTOR_RANGE1 {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 1,
                OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
                ..Default::default()
            },
            D3D12_DESCRIPTOR_RANGE1 {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                NumDescriptors: 1,
                OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
                ..Default::default()
            },
        ];
        let params = [D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                    NumDescriptorRanges: ranges.len() as u32,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        }];
        let bytes = serialize(&params, &samplers).expect("serialized");
        assert_eq!(of_root(&bytes), Some(vec![shadow, sampler_table::LINEAR_CLAMP]));
        assert_eq!(sampler_table::naming(of_root(&bytes).as_deref(), true, true), Naming::Table);
        let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, &bytes) }.expect("its root signature");
        let cs = crate::host::compile(
            "Texture2D<float> depth : register(t0);
             RWTexture2D<float4> lit : register(u0);
             SamplerComparisonState shadow : register(s0);
             SamplerState clamped : register(s1);
             [numthreads(8, 8, 1)]
             void main(uint3 id : SV_DispatchThreadID) {
                 float2 at = (id.xy + 0.5) / 8.0;
                 lit[id.xy] = float4(depth.SampleCmpLevelZero(shadow, at, 0.5), depth.SampleLevel(clamped, at, 0), 0, 1);
             }",
            s!("main"),
            s!("cs_5_1"),
        )
        .expect("the program");
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: cs.as_ptr().cast(), BytecodeLength: cs.len() },
            ..Default::default()
        };
        let pso: ID3D12PipelineState = unsafe { device.CreateComputePipelineState(&desc) }.expect("the pipeline");
        let blob = unsafe { pso.GetCachedBlob() }.expect("its cached blob");
        assert!(unsafe { blob.GetBufferSize() } > 0);
        drop((pso, root, table));
    }
}
