// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use kelvaroq_shader::emit::Vendor;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

static MODE: AtomicU8 = AtomicU8::new(0);

static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn chosen(setting: Option<&str>, vendor: Vendor) -> bool {
    match setting.map(str::trim) {
        Some("0") => false,
        Some("1") => true,
        _ => vendor == Vendor::Intel,
    }
}

pub(crate) fn settle(setting: Option<&str>, vendor: Vendor) -> String {
    let on = chosen(setting, vendor);
    MODE.store(if on { 2 } else { 1 }, Ordering::Relaxed);
    line(setting, on, vendor)
}

pub(crate) fn line(setting: Option<&str>, on: bool, vendor: Vendor) -> String {
    let setting = match setting.map(str::trim) {
        Some("0") => "0",
        Some("1") => "1",
        _ => "auto",
    };
    let maker = match vendor {
        Vendor::Amd => "AMD",
        Vendor::Nvidia => "NVIDIA",
        Vendor::Intel => "Intel",
        Vendor::Other => "other",
    };
    format!(
        "mesh park: {setting} -> {} ({maker})",
        if on { "on" } else { "off" }
    )
}

pub(crate) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    MODE.load(Ordering::Relaxed) == 2
}

pub(super) fn parked() {
    if COUNTS[0].fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            "mesh park: a mesh pipeline gave its place to the park pipeline before other work (first time; \
             KELVAROQ_MESH_PARK)"
        );
    }
}

pub(super) fn bound_again() {
    COUNTS[1].fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn counts() -> [u64; 2] {
    [
        COUNTS[0].load(Ordering::Relaxed),
        COUNTS[1].load(Ordering::Relaxed),
    ]
}

struct Made {
    device: ID3D12Device,
    park: Option<(ID3D12RootSignature, ID3D12PipelineState)>,
}

unsafe impl Send for Made {}

static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());

const SOURCE: &str =
    "float4 main(uint id : SV_VertexID) : SV_Position { return float4(2, 2, 2, 1); }";

pub(super) fn pipeline(list: &ID3D12GraphicsCommandList7) -> Option<ID3D12PipelineState> {
    let mut device: Option<ID3D12Device> = None;
    unsafe { list.GetDevice(&mut device) }.ok()?;
    let device = device?;
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = made.iter().find(|m| m.device.as_raw() == device.as_raw()) {
        return m.park.as_ref().map(|(_, pso)| pso.clone());
    }
    let park = make(&device)
        .inspect_err(|e| tracing::warn!(error = %e, "mesh park: no park pipeline; mesh pipelines stay bound"))
        .ok();
    let pso = park.as_ref().map(|(_, pso)| pso.clone());
    made.push(Made { device, park });
    pso
}

pub(crate) fn make(
    device: &ID3D12Device,
) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    let root = super::root_signature_from_params(device, &[])?;
    let code = super::compile(
        SOURCE,
        windows::core::s!("main"),
        windows::core::s!("vs_5_1"),
    )?;
    let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: unsafe { std::mem::transmute_copy(&root) },
        VS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        SampleMask: u32::MAX,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_POINT,
        NumRenderTargets: 0,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    let pso = unsafe { device.CreateGraphicsPipelineState(&desc) }?;
    Ok((root, pso))
}
