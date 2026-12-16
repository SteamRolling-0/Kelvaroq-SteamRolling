// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_FEATURE_D3D12_OPTIONS16,
    D3D12_FEATURE_DATA_D3D12_OPTIONS16, D3D12_HEAP_TYPE_GPU_UPLOAD, D3D12_MEMORY_POOL_L1,
    ID3D12Device,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4,
};

pub(crate) const AUTO_DEDICATED: u64 = 12 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    Off,
    On,
    Auto,
}

impl Setting {
    pub(crate) fn of(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("1") => Self::On,
            Some(v) if v.eq_ignore_ascii_case("auto") => Self::Auto,
            _ => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Card {
    pub(crate) typed: bool,
    pub(crate) rebar: bool,
    pub(crate) dedicated: u64,
}

pub(crate) fn decide(setting: Setting, card: Card) -> bool {
    match setting {
        Setting::Off => false,
        Setting::On => card.typed,
        Setting::Auto => card.typed && card.rebar && card.dedicated >= AUTO_DEDICATED,
    }
}

fn card(device: &ID3D12Device) -> Card {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    let typed = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS16,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    }
    .is_ok()
        && options.GPUUploadHeapSupported.as_bool();
    let rebar = typed && {
        let heap = unsafe { device.GetCustomHeapProperties(0, D3D12_HEAP_TYPE_GPU_UPLOAD) };
        heap.MemoryPoolPreference == D3D12_MEMORY_POOL_L1
            && heap.CPUPageProperty != D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE
    };
    let dedicated = unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()))
            .and_then(|adapter| adapter.GetDesc1())
    }
    .map_or(0, |desc| desc.DedicatedVideoMemory as u64);
    Card {
        typed,
        rebar,
        dedicated,
    }
}

static CHOSEN: OnceLock<bool> = OnceLock::new();

pub(crate) fn on(device: &ID3D12Device) -> bool {
    *CHOSEN.get_or_init(|| {
        let value = std::env::var("KELVAROQ_GPU_UPLOAD_HEAPS").ok();
        let setting = Setting::of(value.as_deref());
        if setting == Setting::Off {
            if let Some(value) = value {
                tracing::info!(
                    "upload memory: in the PC's memory (KELVAROQ_GPU_UPLOAD_HEAPS={value:?})"
                );
            }
            return false;
        }
        let card = card(device);
        let on = decide(setting, card);
        tracing::info!(
            heap_type = card.typed,
            resizable_bar = card.rebar,
            dedicated_mb = card.dedicated >> 20,
            "upload memory: {} (KELVAROQ_GPU_UPLOAD_HEAPS={setting:?}; auto asks for the type, \
             Resizable BAR and {} MB of the card's own)",
            if on {
                "in the card's memory"
            } else {
                "in the PC's memory"
            },
            AUTO_DEDICATED >> 20
        );
        on
    })
}

pub(crate) fn chosen() -> bool {
    CHOSEN.get().copied().unwrap_or(false)
}
