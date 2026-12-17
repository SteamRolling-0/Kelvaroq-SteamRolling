// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

const K64: u64 = 64 << 10;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::switch("KELVAROQ_DIRECT_READS", super::DIRECT_READS_DEFAULT);
        if on {
            tracing::info!(
                "direct reads on: the cold buffer objects the CPU writes read by the card in the title's memory, not \
                 copied, while the card is short of room for their copies (KELVAROQ_DIRECT_READS)"
            );
        }
        on
    })
}

pub(crate) fn wanted(bytes: u64, demoted: bool) -> bool {
    on() && demoted && crate::memory::card_budget::room_short(bytes)
}

static STATS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
const ALIVE: usize = 0;
const ALIVE_BYTES: usize = 1;
const OPENED: usize = 2;
const ARENA: usize = 3;
const GPU_OWNED: usize = 4;
const NOT_PRIVATE: usize = 5;
const HOST: usize = 6;
const WRITTEN: usize = 7;
const BYTES: usize = 5;

pub(crate) fn in_place_bytes() -> u64 {
    STATS[ALIVE_BYTES].load(Relaxed)
}

fn refused(kind: usize, bytes: u64) {
    STATS[kind].fetch_add(1, Relaxed);
    STATS[kind + BYTES].fetch_add(bytes, Relaxed);
}

fn device13() -> Option<&'static ID3D12Device13> {
    static DEVICE13: OnceLock<Option<ID3D12Device13>> = OnceLock::new();
    if let Some(device) = DEVICE13.get() {
        return device.as_ref();
    }
    let host = crate::host::host()?;
    DEVICE13
        .get_or_init(|| {
            let device = host.device.cast::<ID3D12Device13>().ok();
            if device.is_none() {
                tracing::warn!("direct reads: the runtime has no ID3D12Device13 (OpenExistingHeapFromAddress1): objects are copied");
            }
            device
        })
        .as_ref()
}

fn private_committed(start: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
    };
    let end = start + len;
    let (mut at, mut protect) = (start, None);
    while at < end {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            return false;
        }
        if m.State != MEM_COMMIT || m.Type != MEM_PRIVATE || m.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
            return false;
        }
        if *protect.get_or_insert(m.Protect) != m.Protect {
            return false;
        }
        let next = m.BaseAddress as usize + m.RegionSize;
        if next <= at {
            return false;
        }
        at = next;
    }
    true
}

pub(crate) struct Opened {
    _heap: ID3D12Heap,
    pub(crate) buffer: ID3D12Resource,
}

fn mapping_range(start: u64, len: u64, object: (u64, u64)) -> Option<(usize, usize)> {
    if !start.is_multiple_of(K64) || !len.is_multiple_of(K64) || len == 0 || object.1 == 0 {
        return None;
    }
    let end = start.checked_add(len)?;
    let object_end = object.0.checked_add(object.1)?;
    if object.0 < start || object_end > end {
        return None;
    }
    Some((usize::try_from(start).ok()?, usize::try_from(len).ok()?))
}

#[cfg(test)]
mod mapping_range_tests {
    use super::{K64, mapping_range};

    #[test]
    fn mapping_range_must_be_aligned_and_cover_the_object() {
        assert_eq!(mapping_range(K64, 2 * K64, (K64 + 32, K64)), Some((K64 as usize, (2 * K64) as usize)));
        assert_eq!(mapping_range(K64, 2 * K64, (3 * K64 - 16, 32)), None);
        assert_eq!(mapping_range(K64 + 1, K64, (K64 + 1, 16)), None);
        assert_eq!(mapping_range(K64, 0, (K64, 1)), None);
    }

    #[test]
    fn mapping_range_rejects_address_overflow() {
        assert_eq!(mapping_range(u64::MAX - (K64 - 1), K64, (u64::MAX - 32, 16)), None);
        assert_eq!(mapping_range(K64, K64, (u64::MAX - 7, 16)), None);
    }
}

pub(crate) fn open(start: u64, len: u64, object: (u64, u64)) -> Option<Opened> {
    let (at, n) = mapping_range(start, len, object)?;
    // The placed D3D12 buffer spans the complete rounded heap range, not just the logical object.
    // Refuse the mapping if any page in that exposed range belongs to the pager or GPU-owned memory.
    if crate::memory::pager::meets_window(start, len) {
        refused(ARENA, object.1);
        return None;
    }
    if crate::memory::regions::touches_owned(at, n) || crate::memory::regions::touches_taken(at, n) {
        refused(GPU_OWNED, object.1);
        return None;
    }
    if !private_committed(at, n) {
        refused(NOT_PRIVATE, object.1);
        return None;
    }
    STATS[ALIVE_BYTES].fetch_add(len, Relaxed);
    let made = (|| -> windows::core::Result<Opened> {
        let device13 = device13().ok_or_else(windows::core::Error::empty)?;
        let host = crate::host::host().ok_or_else(windows::core::Error::empty)?;
        let heap: ID3D12Heap = unsafe { device13.OpenExistingHeapFromAddress1(at as *const _, n)? };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: len,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        unsafe { host.device.CreatePlacedResource(&heap, 0, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer)? };
        Ok(Opened { _heap: heap, buffer: buffer.ok_or_else(windows::core::Error::empty)? })
    })();
    match made {
        Ok(opened) => {
            STATS[ALIVE].fetch_add(1, Relaxed);
            if STATS[OPENED].fetch_add(1, Relaxed) == 0 {
                tracing::info!(
                    start = format_args!("{start:#x}"),
                    len,
                    "direct reads: the first buffer object read in place (KELVAROQ_DIRECT_READS)"
                );
            }
            Some(opened)
        }
        Err(e) => {
            STATS[ALIVE_BYTES].fetch_sub(len, Relaxed);
            STATS[HOST + BYTES].fetch_add(object.1, Relaxed);
            if STATS[HOST].fetch_add(1, Relaxed) < 4 {
                tracing::warn!(start = format_args!("{start:#x}"), len, error = %e, "direct reads: the host would not open title memory; a copy instead (said 4 times; counted)");
            }
            None
        }
    }
}

pub(crate) fn closed(len: u64) {
    STATS[ALIVE].fetch_sub(1, Relaxed);
    STATS[ALIVE_BYTES].fetch_sub(len, Relaxed);
}

pub(crate) fn written(address: usize, len: usize) {
    if len == 0 {
        return;
    }
    STATS[WRITTEN].fetch_add(1, Relaxed);
    crate::memory::watch::our_write(address, len, || {
        let end = address + len;
        let mut at = address;
        while at < end {
            unsafe { std::sync::atomic::AtomicU8::from_ptr(at as *mut u8).fetch_or(0, Relaxed) };
            at = (at & !0xFFF) + 0x1000;
        }
    });
}

pub(crate) fn log_activity() {
    let s: [u64; 12] = std::array::from_fn(|i| STATS[i].load(Relaxed));
    let [demoted, promoted] = crate::memory::shadow::direct_moves();
    tracing::info!(
        "direct reads: {} buffer objects in place ({} MB), {} opened since the start; refused {} in the arena, {} in memory          the GPU owns, {} not private memory committed whole, {} by the host; cold copies moved in place {}, hot ones moved          back {}",
        s[ALIVE],
        s[ALIVE_BYTES] >> 20,
        s[OPENED],
        s[ARENA],
        s[GPU_OWNED],
        s[NOT_PRIVATE],
        s[HOST],
        demoted,
        promoted,
    );
}

pub(crate) fn census() -> String {
    let s: [u64; 12] = std::array::from_fn(|i| STATS[i].load(Relaxed));
    let mb = |b: u64| b >> 20;
    let [uploaded, uploaded_bytes] = crate::memory::shadow::uploaded_copies();
    let [taken, taken_bytes] = crate::memory::shadow::taken_copies();
    let [demoted, promoted] = crate::memory::shadow::direct_moves();
    format!(
        "direct reads: {} buffer objects in place ({} MB), {} opened since the start; refused: {} in the arena ({} MB), {} in \
         memory the GPU owns ({} MB), {} not private memory committed whole ({} MB), {} by the host ({} MB); {} ranges told written; copies in the card's memory: buffer objects {} ({} MB), taken buffers {} ({} \
         MB); cold copies moved in place {}, hot ones moved back {}",
        s[ALIVE],
        mb(s[ALIVE_BYTES]),
        s[OPENED],
        s[ARENA],
        mb(s[ARENA + BYTES]),
        s[GPU_OWNED],
        mb(s[GPU_OWNED + BYTES]),
        s[NOT_PRIVATE],
        mb(s[NOT_PRIVATE + BYTES]),
        s[HOST],
        mb(s[HOST + BYTES]),
        s[WRITTEN],
        uploaded,
        mb(uploaded_bytes),
        taken,
        mb(taken_bytes),
        demoted,
        promoted,
    )
}
