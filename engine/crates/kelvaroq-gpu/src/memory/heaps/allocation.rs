// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::growth::Probe;
use super::{
    Kind, MOST, Wait, activity, card_heap_made, geometry_in_pc, join_uploads, mapped_heap_size,
    pc_heap_made, pc_tiles_heap, pc_tiles_refused, pools,
};
use std::sync::atomic::Ordering;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

#[track_caller]
pub(super) fn take(
    device: &ID3D12Device,
    kind: Kind,
    len: u64,
    geometry: bool,
    wait: Wait,
) -> Option<(ID3D12Heap, usize, u64, Kind)> {
    let key = if kind == Kind::Upload && join_uploads() {
        device.as_raw() as usize
    } else {
        0
    };
    let (gate, since) = {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        match pool.probe(key, len) {
            Probe::Cut((heap, number, at)) => return Some((heap, number, at, kind)),
            Probe::Refused => {
                if activity::tracking() {
                    activity::of(kind).misses.fetch_add(1, Ordering::Relaxed);
                }
                return None;
            }
            Probe::Full => (pool.gate(key), pool.publications),
        }
    };
    let activity = activity::tracking().then(|| activity::of(kind));
    if let Some(a) = activity {
        a.misses.fetch_add(1, Ordering::Relaxed);
    }
    let Some(gate) = gate else {
        return grow(device, kind, key, len, geometry, since, activity);
    };
    gate.upload(
        wait,
        activity::of(kind),
        || retry_upload(key, len),
        || grow(device, kind, key, len, geometry, since, activity),
    )
}

pub(super) fn retry_upload(key: usize, len: u64) -> Probe<(ID3D12Heap, usize, u64, Kind)> {
    match pools()[Kind::Upload as usize].probe(key, len) {
        Probe::Cut((heap, number, at)) => Probe::Cut((heap, number, at, Kind::Upload)),
        Probe::Full => Probe::Full,
        Probe::Refused => Probe::Refused,
    }
}

#[track_caller]
fn grow(
    device: &ID3D12Device,
    kind: Kind,
    key: usize,
    len: u64,
    geometry: bool,
    since: u64,
    activity: Option<&activity::Activity>,
) -> Option<(ID3D12Heap, usize, u64, Kind)> {
    let mut size = if kind == Kind::Card && crate::memory::card_budget::small_grain() {
        crate::memory::card_budget::GATE_SMALL_HEAP
    } else {
        mapped_heap_size(kind, crate::memory::commit::compact::small_heaps)
    };
    let mut taken = 0;
    if kind == Kind::Card && crate::memory::card_budget::gate_on() {
        use crate::memory::card_budget::{GATE_SMALL_HEAP, Grow, gate_take};
        if gate_take(size) {
            taken = size;
        } else {
            crate::memory::card_budget::held_at_gate();
            crate::memory::card_budget::pressure::ask(size);
            if let Some((heap, number, at)) = pools()[kind as usize].cut(len) {
                return Some((heap, number, at, kind));
            }
            let small = gate_take(GATE_SMALL_HEAP);
            let route = crate::memory::card_budget::gate_route(
                false,
                small,
                len,
                geometry,
                geometry_in_pc(),
            );
            if small && route != Grow::Small {
                crate::memory::card_budget::ungrow(GATE_SMALL_HEAP);
            }
            match route {
                Grow::Small => {
                    size = GATE_SMALL_HEAP;
                    taken = size;
                    crate::memory::card_budget::add(
                        crate::memory::card_budget::GATE_SMALL_HEAPS,
                        1,
                    );
                }
                Grow::Pc => {
                    if let Some(pc) = take(device, Kind::PcTiles, len, false, Wait::Immediate) {
                        return Some(pc);
                    }
                    crate::memory::card_budget::past_target(size);
                    taken = size;
                }
                Grow::Fits | Grow::Past => {
                    crate::memory::card_budget::past_target(size);
                    taken = size;
                }
            }
        }
    }
    if kind == Kind::PcTiles {
        match crate::memory::commit::room().pc_block(size, MOST) {
            Some(block) => size = block,
            None => {
                pc_tiles_refused(len);
                return None;
            }
        }
    }
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Kind::Upload => crate::host::upload_heap(device),
            Kind::ReadBack => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_READBACK,
                ..Default::default()
            },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
            Kind::PcTiles => pc_tiles_heap(),
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let mut heap: Option<ID3D12Heap> = None;
    let started = crate::host::create_times::start();
    let made = activity::creation(activity, || unsafe { device.CreateHeap(&desc, &mut heap) });
    crate::host::create_times::end(crate::host::create_times::Kind::CopiesHeap, started);
    let Some(heap) = made.ok().and(heap) else {
        crate::memory::card_budget::ungrow(taken);
        if pools()[kind as usize].refuse(key) {
            tracing::warn!(
                kind = kind as usize,
                "no heap for placed buffers: buffers of this kind are committed from now on"
            );
        }
        return None;
    };
    crate::diag::objects_made::at("heap of placed buffers", size);
    crate::memory::host_pools::heap_of_pieces(kind.place(), size);
    if kind.in_card_upload() {
        crate::memory::host_pools::gpu_upload(size, true);
    }
    if activity.is_some() {
        activity::made(kind, size);
    }
    crate::memory::host_pools::prioritize(&heap, kind.place());
    crate::host::name(&heap, || "a heap of placed buffers".into());
    if kind == Kind::Card {
        card_heap_made();
    } else {
        pc_heap_made();
    }
    if kind == Kind::PcTiles {
        crate::memory::card_budget::add(crate::memory::card_budget::CAP_PC_HEAPS, 1);
    }
    let kept = heap.clone();
    let number = {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        if let Some(a) = activity
            && kind == Kind::Upload
            && pool.fits_since(key, len, since)
        {
            a.new_heap_fits.fetch_add(1, Ordering::Relaxed);
        }
        pool.install_for(key, kept, size, len)
    };
    Some((heap, number, 0, kind))
}
