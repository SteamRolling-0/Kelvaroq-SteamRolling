// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod line;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIDevice};use windows::core::Interface;

use super::Host;

const TYPED: [(DXGI_FORMAT, &str); 8] = [
    (DXGI_FORMAT_R11G11B10_FLOAT, "R11G11B10_FLOAT"),
    (DXGI_FORMAT_R16G16B16A16_FLOAT, "R16G16B16A16_FLOAT"),
    (DXGI_FORMAT_R10G10B10A2_UNORM, "R10G10B10A2_UNORM"),
    (DXGI_FORMAT_R8G8B8A8_UNORM, "R8G8B8A8_UNORM"),
    (DXGI_FORMAT_R16G16_FLOAT, "R16G16_FLOAT"),
    (DXGI_FORMAT_R16_FLOAT, "R16_FLOAT"),
    (DXGI_FORMAT_B8G8R8A8_UNORM, "B8G8R8A8_UNORM"),
    (DXGI_FORMAT_B5G6R5_UNORM, "B5G6R5_UNORM"),
];

const RT_FORMAT_REPLACEMENTS: [(DXGI_FORMAT, &str, &str); 3] = [
    (DXGI_FORMAT_B5G5R5A1_UNORM, "B5G5R5A1_UNORM", "R8G8B8A8_UNORM"),
    (DXGI_FORMAT_B4G4R4A4_UNORM, "B4G4R4A4_UNORM", "R8G8B8A8_UNORM"),
    (DXGI_FORMAT_R9G9B9E5_SHAREDEXP, "R9G9B9E5_SHAREDEXP", "R16G16B16A16_FLOAT"),
];

fn ask<T: Default>(device: &ID3D12Device, feature: D3D12_FEATURE) -> Option<T> {
    let mut data = T::default();
    unsafe { device.CheckFeatureSupport(feature, (&raw mut data).cast(), size_of::<T>() as u32) }
        .is_ok()
        .then_some(data)
}

fn format_support(device: &ID3D12Device, format: DXGI_FORMAT) -> (i32, i32) {
    let mut data = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut data).cast(), size_of_val(&data) as u32)
    };
    if asked.is_ok() { (data.Support1.0, data.Support2.0) } else { (0, 0) }
}

fn shader_model(device: &ID3D12Device) -> u32 {
    for asked in (0x60..=0x69).rev() {
        let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL(asked) };
        let ok = unsafe {
            device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32)
        };
        if ok.is_ok() {
            return model.HighestShaderModel.0 as u32;
        }
    }
    0
}

fn gather(host: &Host) -> line::Caps {
    let device = &host.device;
    let mut c = line::Caps::default();
    if let Some(adapter) = &host.adapter {
        unsafe {
            if let Ok(desc) = adapter.GetDesc1() {
                let len = desc.Description.iter().position(|&ch| ch == 0).unwrap_or(desc.Description.len());
                c.card = String::from_utf16_lossy(&desc.Description[..len]);
                c.vendor = desc.VendorId;
                c.device = desc.DeviceId;
                c.memory_mb = desc.DedicatedVideoMemory as u64 >> 20;
                c.driver = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).ok().map_or_else(
                    || "unknown".to_owned(),
                    |v| crate::overlay::panel::system::driver_version(v as u64, desc.VendorId),
                );
            }
            let mut own = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut own).is_ok() {
                c.budget_mb = Some(own.Budget >> 20);
            }
        }
    }
    c.emulated_mb = crate::memory::ballast::emulated() >> 20;
    c.share_under_mb = crate::memory::card_budget::share_line() >> 20;
    c.share_asked = crate::memory::card_budget::share_asked();
    c.share_setting = crate::memory::card_budget::share_setting();
    c.shader_model = shader_model(device);
    let options = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS>(device, D3D12_FEATURE_D3D12_OPTIONS);
    let options1 = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS1>(device, D3D12_FEATURE_D3D12_OPTIONS1);
    if let Some(o) = &options {
        c.min_precision = o.MinPrecisionSupport.0 as u32;
        c.typed_loads_additional = o.TypedUAVLoadAdditionalFormats.as_bool();
        c.tiled_tier = o.TiledResourcesTier.0 as u32;
        c.binding_tier = o.ResourceBindingTier.0 as u32;
        c.heap_tier = o.ResourceHeapTier.0 as u32;
    }
    c.wave = options1.map(|o| (o.WaveLaneCountMin, o.WaveLaneCountMax));
    c.depth_bounds = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS2>(device, D3D12_FEATURE_D3D12_OPTIONS2)
        .is_some_and(|o| o.DepthBoundsTestSupported.as_bool());
    c.native_16 = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS4>(device, D3D12_FEATURE_D3D12_OPTIONS4)
        .is_some_and(|o| o.Native16BitShaderOpsSupported.as_bool());
    c.ray_tracing_tier = crate::raytracing::absent::device_tier(device).max(0) as u32;
    c.mesh_shader_tier = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS7>(device, D3D12_FEATURE_D3D12_OPTIONS7)
        .map_or(0, |o| o.MeshShaderTier.0 as u32);
    c.unaligned_block = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS8>(device, D3D12_FEATURE_D3D12_OPTIONS8)
        .is_some_and(|o| o.UnalignedBlockTexturesSupported.as_bool());
    let flag = |b: Option<bool>| b.unwrap_or(false);
    c.features = vec![
        ("wave ops", flag(options1.map(|o| o.WaveOps.as_bool()))),
        ("int64", flag(options1.map(|o| o.Int64ShaderOps.as_bool()))),
        ("doubles", flag(options.map(|o| o.DoublePrecisionFloatShaderOps.as_bool()))),
        (
            "barycentrics",
            flag(
                ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS3>(device, D3D12_FEATURE_D3D12_OPTIONS3)
                    .map(|o| o.BarycentricsSupported.as_bool()),
            ),
        ),
        ("ROVs", flag(options.map(|o| o.ROVsSupported.as_bool()))),
        ("PS stencil ref", flag(options.map(|o| o.PSSpecifiedStencilRefSupported.as_bool()))),
        (
            "64-bit typed atomics",
            flag(
                ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS9>(device, D3D12_FEATURE_D3D12_OPTIONS9)
                    .map(|o| o.AtomicInt64OnTypedResourceSupported.as_bool()),
            ),
        ),
        (
            "64-bit heap atomics",
            flag(
                ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS11>(device, D3D12_FEATURE_D3D12_OPTIONS11)
                    .map(|o| o.AtomicInt64OnDescriptorHeapResourceSupported.as_bool()),
            ),
        ),
    ];
    let (_, relaxed, device10) = host.format_casting();
    (c.relaxed_casting, c.device10) = (relaxed, device10);
    c.gpu_upload = ask::<D3D12_FEATURE_DATA_D3D12_OPTIONS16>(device, D3D12_FEATURE_D3D12_OPTIONS16)
        .is_some_and(|o| o.GPUUploadHeapSupported.as_bool());
    c.typed = TYPED
        .iter()
        .map(|&(format, name)| {
            let (one, two) = format_support(device, format);
            let load = two & D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD.0 != 0;
            let store = one & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0;
            (name, load, store)
        })
        .collect();
    let both = D3D12_FORMAT_SUPPORT1_RENDER_TARGET.0 | D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0;
    c.stand_ins = RT_FORMAT_REPLACEMENTS
        .iter()
        .map(|&(format, name, stand_in)| (name, format_support(device, format).0 & both != both, stand_in))
        .collect();
    c.views = crate::submission::descriptor::host::view_heap_size();
    c.title_end = crate::submission::descriptor::host::title_end(c.views);
    c
}

pub(crate) fn log() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let Some(host) = super::made() else { return };
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "host capabilities: {}; {}",
            line::line(&gather(host)),
            host.batch_copies
        );
    });
}
