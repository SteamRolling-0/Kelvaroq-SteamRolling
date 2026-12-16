// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

use super::{Kind, METHODS, Piece, STEP};

const FRESH_HEAP: u64 = 16 << 20;
const FRESH_MOST: u64 = 1 << 20;

const SMALL_HEAP: u64 = 256 << 10;

fn small_heap(len: u64) -> u64 {
    len.max(1).next_multiple_of(SMALL_HEAP)
}

fn compact_copy(vendor: u32, kind: Kind, len: u64) -> bool {
    vendor == 0x1002 && kind == Kind::Card && len <= 192 << 10
}

fn prefer_small(kind: Kind, len: u64) -> bool {
    static VENDOR: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
        if std::env::var("KELVAROQ_AMD_COPY_HEAPS").is_ok_and(|s| s.trim() == "0") {
            0
        } else {
            crate::host::profile_card().0
        }
    });
    crate::memory::ballast::small_card() && compact_copy(*VENDOR, kind, len)
}

fn small_under_pressure() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| small_under_pressure_for(std::env::var("KELVAROQ_SMALL_COPIES_UNDER_PRESSURE").ok().as_deref()))
}

fn small_under_pressure_for(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

static SMALL_MADE: [[AtomicU64; 2]; 2] = [[const { AtomicU64::new(0) }; 2], [const { AtomicU64::new(0) }; 2]];

const FULL_SLACK: u64 = 64 << 20;

fn full_bound(held: u64, live: u64, size: u64) -> bool {
    held + size <= live + FULL_SLACK
}

fn full_on() -> bool {
    static ASKED: std::sync::OnceLock<FullRule> = std::sync::OnceLock::new();
    let rule = *ASKED.get_or_init(|| {
        let rule = full_rule_of(std::env::var("KELVAROQ_SMALL_COPY_HEAPS_FULL").ok().as_deref());
        tracing::info!(
            "small copies on a full card: whole heaps within {} MB of their live pieces where the card's room refuses \
             one (KELVAROQ_SMALL_COPY_HEAPS_FULL {}), beyond it the small heaps",
            FULL_SLACK >> 20,
            match rule {
                FullRule::Every => "unset: on every budget, 8 GB cards included",
                FullRule::Forced => "=1: on every budget, even before one is known",
                FullRule::Large => "=large: on a budget of 10240 MB or more only",
                FullRule::Off => "=0: off, the small heaps at once",
            }
        );
        rule
    });
    full_on_for(rule, crate::memory::card_budget::figures().map(|f| f.budget))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FullRule {
    Every,
    Forced,
    Large,
    Off,
}

fn full_rule_of(value: Option<&str>) -> FullRule {
    match value.map(str::trim) {
        Some("0") => FullRule::Off,
        Some("1") => FullRule::Forced,
        Some("large") => FullRule::Large,
        _ => FullRule::Every,
    }
}

fn asked_of(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    }
}

fn full_on_for(rule: FullRule, budget: Option<u64>) -> bool {
    match rule {
        FullRule::Every => budget.is_some(),
        FullRule::Forced => true,
        FullRule::Large => budget.is_some_and(|b| b >= crate::memory::card_budget::CAP_UNDER),
        FullRule::Off => false,
    }
}

static FULL_MADE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Make {
    Whole,
    Full,
    Small,
    Committed,
}

fn make_of(whole: bool, small: bool, room: impl FnOnce() -> bool, full: impl FnOnce() -> bool) -> Make {
    if whole && room() {
        Make::Whole
    } else if whole && full() {
        Make::Full
    } else if small {
        Make::Small
    } else {
        Make::Committed
    }
}

struct Fresh {
    heap: ID3D12Heap,
    size: u64,
    cut: u64,
    back: u64,
}

#[derive(Default)]
struct FreshPool {
    heaps: Vec<Option<Fresh>>,
    current: Option<usize>,
    refused: bool,
}
unsafe impl Send for FreshPool {}

static FRESH: Mutex<[FreshPool; 2]> = Mutex::new([
    FreshPool { heaps: Vec::new(), current: None, refused: false },
    FreshPool { heaps: Vec::new(), current: None, refused: false },
]);

static FRESH_MAKING: [Mutex<()>; 2] = [Mutex::new(()), Mutex::new(())];

static FRESH_BYTES: [[AtomicU64; 2]; 2] = [[const { AtomicU64::new(0) }; 2], [const { AtomicU64::new(0) }; 2]];

static FRESH_COUNTS: [[AtomicU64; 8]; 2] = [[const { AtomicU64::new(0) }; 8], [const { AtomicU64::new(0) }; 8]];

fn fresh_slot(kind: Kind) -> Option<usize> {
    match kind {
        Kind::Card => Some(0),
        Kind::Shared => Some(1),
        Kind::Upload | Kind::ReadBack | Kind::PcTiles => None,
    }
}

pub(crate) fn fresh_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = fresh_on_for(std::env::var("KELVAROQ_SMALL_COPY_HEAPS").ok().as_deref());
        tracing::info!(
            "small copies: {} (KELVAROQ_SMALL_COPY_HEAPS)",
            if on {
                "fresh pieces of 16 MB heaps on every card (unset or =1; =0 commits each)"
            } else {
                "each one committed (=0)"
            }
        );
        on
    })
}

fn fresh_on_for(value: Option<&str>) -> bool {
    asked_of(value).unwrap_or(true)
}

fn fresh_bound(held: u64, live: u64, size: u64) -> bool {
    held + size <= live + live / 4 + (64 << 20)
}

#[cfg(test)]
pub(super) fn live_card_bytes_for_test() -> u64 {
    FRESH_BYTES[fresh_slot(Kind::Card).unwrap()][1].load(Ordering::Relaxed)
}

fn fresh_fits(cut: Option<u64>, len: u64, size: u64) -> Option<u64> {
    cut.filter(|&cut| cut + len <= size)
}

fn fresh_cut(pool: &mut FreshPool, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    let current = pool.current?;
    let fresh = pool.heaps[current].as_mut()?;
    match fresh_fits(Some(fresh.cut), len, fresh.size) {
        Some(at) => {
            fresh.cut += len;
            Some((fresh.heap.clone(), current, at))
        }
        None => None,
    }
}

fn fresh_close(pool: &mut FreshPool) -> Option<Fresh> {
    let current = pool.current.take()?;
    if pool.heaps[current].as_ref().is_some_and(|f| f.back == f.cut) { pool.heaps[current].take() } else { None }
}

#[track_caller]
pub(crate) fn fresh_buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::memory::host_pools::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let len = size.max(1).next_multiple_of(STEP);
    let slot = fresh_slot(kind)?;
    if !fresh_on() || len > FRESH_MOST {
        return None;
    }
    if super::recycle::enabled()
        && state == D3D12_RESOURCE_STATE_COMMON
        && flags == D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        && let Some(buffer) = super::recycle::take(device, kind, pool, size)
    {
        return Some(buffer);
    }
    let lock = || FRESH.lock().unwrap_or_else(|e| e.into_inner());
    let mut taken = fresh_cut(&mut lock()[slot], len);
    if taken.is_none() {
        let _making = FRESH_MAKING[slot].lock().unwrap_or_else(|e| e.into_inner());
        let closed = {
            let mut fresh = lock();
            taken = fresh_cut(&mut fresh[slot], len);
            if taken.is_none() { fresh_close(&mut fresh[slot]) } else { None }
        };
        if let Some(closed) = closed {
            fresh_released(slot, kind, closed);
        }
        if taken.is_none() {
            taken = fresh_make(device, kind, slot, len);
        }
    }
    let (heap, number, at) = taken?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    FRESH_BYTES[slot][1].fetch_add(len, Ordering::Relaxed);
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        fresh_back(kind, number, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(error = ?placed.err(), size, "a fresh piece could not hold a buffer: committed instead (said once)");
        });
        return None;
    };
    let buffer = Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
        origin: super::Origin::Fresh,
    }
    .attach(buffer)?;
    FRESH_COUNTS[slot][0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

fn fresh_make(device: &ID3D12Device, kind: Kind, slot: usize, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
    if lock_fresh()[slot].refused {
        return None;
    }
    let [held, live] = FRESH_BYTES[slot].each_ref().map(|b| b.load(Ordering::Relaxed));
    let small = small_under_pressure() && fresh_bound(held, live, small_heap(len));
    let whole = !(small && prefer_small(kind, len)) && fresh_bound(held, live, FRESH_HEAP);
    if !whole && !small {
        FRESH_COUNTS[slot][4].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let gated = kind == Kind::Card;
    let room = || {
        if crate::memory::card_budget::pressure::shedding()
            || (gated && !crate::memory::card_budget::gate_take(FRESH_HEAP))
        {
            return false;
        }
        if gated && !crate::memory::card_budget::may_place(FRESH_HEAP) {
            crate::memory::card_budget::ungrow(FRESH_HEAP);
            return false;
        }
        true
    };
    let full = || {
        gated && !crate::memory::card_budget::pressure::commit_near() && full_on() && full_bound(held, live, FRESH_HEAP)
    };
    let made_as = make_of(whole, small, room, full);
    let size = match made_as {
        Make::Whole => FRESH_HEAP,
        Make::Full => {
            crate::memory::card_budget::required_heap(FRESH_HEAP);
            FRESH_HEAP
        }
        Make::Small => {
            if gated {
                crate::memory::card_budget::required_heap(small_heap(len));
            }
            small_heap(len)
        }
        Make::Committed => {
            FRESH_COUNTS[slot][5].fetch_add(1, Ordering::Relaxed);
            return None;
        }
    };
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            _ => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let started = std::time::Instant::now();
    let mut heap: Option<ID3D12Heap> = None;
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    FRESH_COUNTS[slot][2].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
    crate::host::create_times::note(crate::host::create_times::Kind::CopiesHeap, started);
    let Some(heap) = made.ok().and(heap) else {
        if gated {
            crate::memory::card_budget::ungrow(size);
        }
        let mut fresh = lock_fresh();
        if !fresh[slot].refused {
            fresh[slot].refused = true;
            tracing::warn!(slot, "no heap of fresh pieces: the copies' small buffers are committed from now on");
        }
        return None;
    };
    FRESH_COUNTS[slot][1].fetch_add(1, Ordering::Relaxed);
    FRESH_BYTES[slot][0].fetch_add(size, Ordering::Relaxed);
    crate::diag::objects_made::at("heap of fresh pieces", size);
    crate::memory::host_pools::heap_of_pieces(kind.place(), size);
    crate::memory::host_pools::prioritize(&heap, kind.place());
    if made_as == Make::Small {
        SMALL_MADE[slot][0].fetch_add(1, Ordering::Relaxed);
        SMALL_MADE[slot][1].fetch_add(size, Ordering::Relaxed);
    }
    if made_as == Make::Full {
        FULL_MADE[slot].fetch_add(1, Ordering::Relaxed);
    }
    if matches!(made_as, Make::Small | Make::Full) {
        // Live copies of title memory made while the card is full: kept ahead of what the system
        // moves out first.
        if kind == Kind::Card
            && let Ok(pageable) = heap.cast::<ID3D12Pageable>()
        {
            crate::memory::host_pools::set_level(&[Some(pageable)], crate::memory::card_budget::Level::Top);
        }
    }
    crate::host::name(&heap, || "a heap of fresh pieces (zeroed host copies)".into());
    let mut fresh = lock_fresh();
    let pool = &mut fresh[slot];
    let made = Fresh { heap: heap.clone(), size, cut: len, back: 0 };
    let number = match pool.heaps.iter().position(Option::is_none) {
        Some(i) => {
            pool.heaps[i] = Some(made);
            i
        }
        None => {
            pool.heaps.push(Some(made));
            pool.heaps.len() - 1
        }
    };
    pool.current = Some(number);
    Some((heap, number, 0))
}

fn lock_fresh() -> std::sync::MutexGuard<'static, [FreshPool; 2]> {
    FRESH.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn fresh_back(kind: Kind, number: usize, len: u64) {
    let Some(slot) = fresh_slot(kind) else { return };
    FRESH_BYTES[slot][1].fetch_sub(len, Ordering::Relaxed);
    let released = {
        let mut fresh = lock_fresh();
        let pool = &mut fresh[slot];
        let Some(Some(f)) = pool.heaps.get_mut(number) else { return };
        f.back += len;
        if pool.current != Some(number) && f.back == f.cut { pool.heaps[number].take() } else { None }
    };
    if let Some(heap) = released {
        fresh_released(slot, kind, heap);
    }
}

fn fresh_released(slot: usize, kind: Kind, heap: Fresh) {
    FRESH_BYTES[slot][0].fetch_sub(heap.size, Ordering::Relaxed);
    FRESH_COUNTS[slot][3].fetch_add(1, Ordering::Relaxed);
    crate::memory::host_pools::heap_of_pieces_gone(kind.place(), heap.size);
    drop(heap);
}

pub(crate) fn committed_small(kind: Kind, size: u64, micros: u64) {
    if let Some(slot) = fresh_slot(kind)
        && size.max(1).next_multiple_of(STEP) <= FRESH_MOST
    {
        FRESH_COUNTS[slot][6].fetch_add(1, Ordering::Relaxed);
        FRESH_COUNTS[slot][7].fetch_add(micros, Ordering::Relaxed);
    }
}

pub(crate) fn fresh_line() {
    let place = |slot: usize| {
        let c = FRESH_COUNTS[slot].each_ref().map(|c| c.swap(0, Ordering::Relaxed));
        let [held, live] = FRESH_BYTES[slot].each_ref().map(|b| b.load(Ordering::Relaxed) >> 20);
        format!(
            "pieces={} heaps_made={} ({:.1} ms) released={} refused_bound={} refused_pressure={} held_mb={held} live_mb={live} \
             committed_small={} ({:.1} ms) small_heaps={} ({} KiB) full_heaps={}",
            c[0],
            c[1],
            c[2] as f64 / 1e3,
            c[3],
            c[4],
            c[5],
            c[6],
            c[7] as f64 / 1e3,
            SMALL_MADE[slot][0].swap(0, Ordering::Relaxed),
            SMALL_MADE[slot][1].swap(0, Ordering::Relaxed) >> 10,
            FULL_MADE[slot].swap(0, Ordering::Relaxed),
        )
    };
    tracing::info!(
        "small copies (KELVAROQ_SMALL_COPY_HEAPS {}; the card full, whole heaps within {} MB {} \
         (KELVAROQ_SMALL_COPY_HEAPS_FULL); under pressure, small heaps {}) since the last line: the card {}; the PC {}; {}{}",
        if fresh_on() {
            "on (unset or =1): fresh pieces of 16 MB heaps on every card"
        } else {
            "off (=0): each one committed"
        },
        FULL_SLACK >> 20,
        if full_on() { "on" } else { "off" },
        if small_under_pressure() { "on (KELVAROQ_SMALL_COPIES_UNDER_PRESSURE)" } else { "off" },
        place(0),
        place(1),
        super::census::line(),
        super::recycle::line(),
    );
}
