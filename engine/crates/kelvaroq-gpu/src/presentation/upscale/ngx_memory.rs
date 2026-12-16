// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM, D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_L1,
    D3D12_RESIDENCY_PRIORITY_HIGH, D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Pageable, ID3D12Resource,
};
use windows::core::Interface;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_NGX_HIGH").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "NGX resources: {} (KELVAROQ_NGX_HIGH)",
            if on {
                "made by the layer, committed, those on the card at the high residency priority, so that a full card \
                 moves the streamed textures before DLSS's and frame generation's memory"
            } else {
                "made by NGX itself, at the normal residency priority"
            }
        );
        on
    })
}

static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn counts() -> [u64; 4] {
    std::array::from_fn(|i| COUNTS[i].load(Relaxed))
}

static LIVE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn live() -> [u64; 2] {
    std::array::from_fn(|i| LIVE[i].load(Relaxed))
}

fn note_live(live: &[AtomicU64; 2], bytes: u64, made: bool) {
    if made {
        live[0].fetch_add(1, Relaxed);
        live[1].fetch_add(bytes, Relaxed);
    } else {
        let less = |by: u64| move |v: u64| Some(v.saturating_sub(by));
        let _ = live[0].fetch_update(Relaxed, Relaxed, less(1));
        let _ = live[1].fetch_update(Relaxed, Relaxed, less(bytes));
    }
}

fn size_of_desc(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> u64 {
    unsafe { device.GetResourceAllocationInfo(0, &[*desc]).SizeInBytes }
}

pub(crate) fn give(map: &crate::presentation::upscale::dlss::Map) {
    if !on() {
        return;
    }
    map.set_pointer(c"ResourceAllocCallback", allocate as *const c_void);
    map.set_pointer(c"ResourceReleaseCallback", release as *const c_void);
}

extern "C" fn allocate(desc: *mut D3D12_RESOURCE_DESC, state: i32, heap: *mut D3D12_HEAP_PROPERTIES, out: *mut *mut c_void) {
    if out.is_null() {
        return;
    }
    unsafe { *out = std::ptr::null_mut() };
    let Some(host) = crate::host::host() else { return };
    let (Some(desc), Some(heap)) = (unsafe { desc.as_ref() }, unsafe { heap.as_ref() }) else { return };
    let mut made: Option<ID3D12Resource> = None;
    let result = unsafe {
        host.device.CreateCommittedResource(heap, D3D12_HEAP_FLAG_NONE, desc, D3D12_RESOURCE_STATES(state), None, &mut made)
    };
    let resource = match (result, made) {
        (Ok(()), Some(resource)) => resource,
        (result, _) => {
            if COUNTS[3].fetch_add(1, Relaxed) == 0 {
                tracing::warn!(error = ?result.err(), desc = ?desc, "NGX resources: the host refused one (said once; counted)");
            }
            return;
        }
    };
    COUNTS[0].fetch_add(1, Relaxed);
    let bytes = size_of_desc(&host.device, desc);
    COUNTS[1].fetch_add(bytes, Relaxed);
    note_live(&LIVE, bytes, true);
    let on_card = heap.Type == D3D12_HEAP_TYPE_DEFAULT
        || (heap.Type == D3D12_HEAP_TYPE_CUSTOM && heap.MemoryPoolPreference == D3D12_MEMORY_POOL_L1);
    if on_card
        && let (Some(device), Ok(pageable)) = (crate::memory::host_pools::device1(), resource.cast::<ID3D12Pageable>())
    {
        let objects = [Some(pageable)];
        let priorities = [D3D12_RESIDENCY_PRIORITY_HIGH];
        if unsafe { device.SetResidencyPriority(1, objects.as_ptr(), priorities.as_ptr()) }.is_ok() {
            COUNTS[2].fetch_add(1, Relaxed);
        }
    }
    crate::host::name(&resource, || format!("NGX's own {}x{}", desc.Width, desc.Height));
    unsafe { *out = resource.into_raw() };
}

extern "C" fn release(resource: *mut c_void) {
    if resource.is_null() {
        return;
    }
    let unknown = unsafe { windows::core::IUnknown::from_raw(resource) };
    if let (Some(host), Ok(made)) = (crate::host::host(), unknown.cast::<ID3D12Resource>()) {
        let desc = unsafe { made.GetDesc() };
        note_live(&LIVE, size_of_desc(&host.device, &desc), false);
    }
    crate::host::retire(unknown);
}
