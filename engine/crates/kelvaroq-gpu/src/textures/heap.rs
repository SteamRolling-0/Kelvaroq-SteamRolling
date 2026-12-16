// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn kelvaroq_d3d12ma_create(
        device: *mut c_void,
        adapter: *mut c_void,
        blocks: *const u64,
        low: i32,
        bound: Option<extern "C" fn(u64, u64, u64) -> i32>,
        heaps: *mut *mut c_void,
    ) -> HRESULT;
    fn kelvaroq_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
        heap: *mut *mut c_void,
    ) -> HRESULT;
    fn kelvaroq_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn kelvaroq_d3d12ma_drain(heaps: *const *mut c_void, n: u32);
    fn kelvaroq_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
    fn kelvaroq_d3d12ma_on_create(callback: Option<extern "C" fn(u32, u64)>);
    fn kelvaroq_d3d12ma_pool(heaps: *mut c_void, at: i32, block: *mut u64, held: *mut u64, taken: *mut u64, ahead: *mut i32);
    fn kelvaroq_d3d12ma_make_ahead(heaps: *mut c_void, at: i32, made: *mut i32) -> HRESULT;
    fn kelvaroq_d3d12ma_drop_ahead(heaps: *mut c_void, at: i32) -> i32;
}

mod ahead;
pub(crate) use ahead::line as ahead_line;

const HOW_MADE: u32 = 16;
const HOW_AHEAD: u32 = 32;
const HOW_POOL_SHIFT: u32 = 6;

fn streamed_low() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_STREAMED_LOW").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "streamed textures' heaps: {} (KELVAROQ_STREAMED_LOW)",
            if on {
                "the low residency priority (but the targets'): a full card moves them first"
            } else {
                "the normal residency priority, as DLSS's and the swap chain's memory"
            }
        );
        on
    })
}

pub(crate) const BLOCK: u64 = 64 << 20;

static BLOCKS: OnceLock<[u64; 5]> = OnceLock::new();

pub(crate) fn block() -> u64 {
    BLOCKS.get().map_or(BLOCK, |b| b.iter().copied().max().unwrap_or(BLOCK))
}

struct Allocator(*mut c_void);
unsafe impl Send for Allocator {}
unsafe impl Sync for Allocator {}

static ALLOCATOR: OnceLock<Option<Allocator>> = OnceLock::new();

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    if let Some(made) = ALLOCATOR.get() {
        return made.as_ref();
    }
    let grain = crate::memory::card_budget::small_grain();
    ALLOCATOR
        .get_or_init(|| {
            let blocks = *BLOCKS.get_or_init(|| {
                if grain { crate::memory::card_budget::GRAIN_BLOCKS } else { [BLOCK, BLOCK, BLOCK, 0, 0] }
            });
            let bound =
                grain.then_some(crate::memory::card_budget::waste_bound as extern "C" fn(u64, u64, u64) -> i32);
            let made = unsafe {
                (|| -> windows::core::Result<Allocator> {
                    let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                        .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
                    let mut allocator = std::ptr::null_mut();
                    let levels = crate::memory::card_budget::levels_on() || crate::memory::host_pools::small_priorities();
                    let low = i32::from(!levels && streamed_low())
                        | (i32::from(crate::memory::card_budget::pressure::on() || levels) << 1);
                    kelvaroq_d3d12ma_create(
                        host.device.as_raw(),
                        adapter.as_raw(),
                        blocks.as_ptr(),
                        low,
                        bound,
                        &mut allocator,
                    )
                    .ok()?;
                    if crate::host::create_times::on() {
                        kelvaroq_d3d12ma_on_create(Some(crate::host::create_times::from_allocator));
                    }
                    Ok(Allocator(allocator))
                })()
            };
            match made {
                Ok(allocator) => {
                    ahead::start();
                    if grain {
                        tracing::info!(
                            "placed textures: host textures cut from D3D12 Memory Allocator's heaps in the layer's \
                             pools by size (the small grain): {} MB on 4 KiB, {} MB up to 1 MiB, {} MB up to 4 MiB, {} MB \
                             larger, {} MB for the targets, a heap made while the card's budget and the waste bound \
                             allow",
                            blocks[2] >> 20,
                            blocks[3] >> 20,
                            blocks[4] >> 20,
                            blocks[0] >> 20,
                            blocks[1] >> 20
                        );
                    } else {
                        tracing::info!(
                            "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                             layer's pools, a heap made while the card's budget allows",
                            BLOCK >> 20
                        );
                    }
                    Some(allocator)
                }
                Err(e) => {
                    tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made");
                    None
                }
            }
        })
        .as_ref()
}

fn heap_room(host: &crate::host::Host, desc: *const D3D12_RESOURCE_DESC) -> u64 {
    if !crate::memory::card_budget::real_size_on() {
        return block();
    }
    let real = unsafe { host.device.GetResourceAllocationInfo(0, &[*desc]) }.SizeInBytes;
    crate::memory::card_budget::heap_room(true, block(), (real != u64::MAX).then_some(real))
}

fn second_chance(room: u64) -> Option<crate::memory::card_budget::Hold> {
    use crate::memory::card_budget as budget;
    if budget::real_size_on() {
        budget::ceiling_hold(room)
    } else {
        budget::ceiling_room(block()).then(budget::Hold::none)
    }
}

#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved, mut heap) = (0u64, 0u32, 0u64, std::ptr::null_mut());
    let required = unsafe { &*desc }.Flags.0
        & (windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0
            | windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0)
        != 0;
    crate::memory::card_budget::say_report();
    let gate = crate::memory::card_budget::gate_on();
    let room = if gate { heap_room(host, desc) } else { block() };
    let hold = if gate { crate::memory::card_budget::gate_hold(room) } else { None };
    let past_cap = gate && hold.is_none();
    let grow = if !gate {
        i32::from(crate::memory::card_budget::may_grow(block()))
    } else if !past_cap {
        1
    } else {
        crate::memory::card_budget::held_at_gate();
        if required { 0 } else { 2 }
    };
    let mut took = std::time::Instant::now();
    let made = unsafe {
        kelvaroq_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow,
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
            &mut heap,
        )
    };
    let mut call = took.elapsed();
    drop(hold);
    let made = if grow == 2 && (made.is_err() || texture.is_null()) {
        crate::memory::card_budget::pressure::ask(block());
        took = std::time::Instant::now();
        let made = unsafe {
            kelvaroq_d3d12ma_texture(
                allocator.0,
                host.device.as_raw(),
                desc,
                state.0,
                2,
                &mut texture,
                &mut bytes,
                &mut how,
                &mut saved,
                &mut heap,
            )
        };
        call = took.elapsed();
        made
    } else {
        made
    };
    let made = if grow == 2 && (made.is_err() || texture.is_null()) {
        match second_chance(room) {
            Some(held) => {
                crate::memory::card_budget::add(crate::memory::card_budget::GATE_CEILING_HEAPS, 1);
                took = std::time::Instant::now();
                let made = unsafe {
                    kelvaroq_d3d12ma_texture(
                        allocator.0,
                        host.device.as_raw(),
                        desc,
                        state.0,
                        0,
                        &mut texture,
                        &mut bytes,
                        &mut how,
                        &mut saved,
                        &mut heap,
                    )
                };
                call = took.elapsed();
                drop(held);
                made
            }
            None => {
                crate::memory::card_budget::add(crate::memory::card_budget::GATE_CEILING_REFUSED, 1);
                made
            }
        }
    } else {
        made
    };
    if made.is_err() || texture.is_null() {
        if let Some(texture) = in_pc_memory(host, desc, state, made) {
            if past_cap {
                crate::memory::card_budget::add(crate::memory::card_budget::CAP_TEXTURES_PC, 1);
            }
            return Some(texture);
        }
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    let pool = ((how >> HOW_POOL_SHIFT) & 7) as usize;
    if how & HOW_MADE != 0 {
        ahead::made_placing(pool, call, false);
    } else if how & 3 == 2 {
        ahead::made_placing(pool, call, true);
    }
    if how & HOW_AHEAD != 0 {
        ahead::taken(pool);
    }
    match how & 3 {
        1 => {
            crate::memory::card_budget::add(crate::memory::card_budget::PAST_TARGET, 1);
            if past_cap {
                crate::memory::card_budget::past_target(0);
            }
        }
        2 => {
            crate::memory::card_budget::add(crate::memory::card_budget::OWN_HEAP, 1);
            if how & 8 != 0 {
                crate::memory::card_budget::add(crate::memory::card_budget::GRAIN_OWN, 1);
            }
            if past_cap {
                crate::memory::card_budget::past_target(0);
            }
        }
        _ => {}
    }
    crate::memory::card_budget::add(crate::memory::card_budget::PLACED, 1);
    if how & 4 != 0 {
        crate::memory::card_budget::add(crate::memory::card_budget::PLACED_SMALL, 1);
        crate::memory::card_budget::add(crate::memory::card_budget::PLACED_SMALL_SAVED, saved);
    }
    crate::diag::objects_made::at("texture placed in a heap", bytes);
    let texture = unsafe { ID3D12Resource::from_raw(texture) };
    if !heap.is_null() && tracked() {
        track(&texture, heap as usize, bytes, required);
    }
    Some(texture)
}

static IN_PC: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn in_pc_memory(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    refused: HRESULT,
) -> Option<ID3D12Resource> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_CUSTOM,
        D3D12_MEMORY_POOL_L0,
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_CUSTOM,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_NOT_AVAILABLE,
        MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
        CreationNodeMask: 0,
        VisibleNodeMask: 0,
    };
    let mut texture: Option<ID3D12Resource> = None;
    let made = unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut texture) };
    let texture = made.ok().and(texture)?;
    let _ = unsafe { texture.SetPrivateData(&IN_PC_KEY, 1, Some((&raw const IN_PC_MARK).cast())) };
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Streamed, &heap, &texture);
    let bytes = unsafe { host.device.GetResourceAllocationInfo(0, &[texture.GetDesc()]).SizeInBytes };
    let n = IN_PC[0].fetch_add(1, Relaxed) + 1;
    let all = IN_PC[1].fetch_add(bytes, Relaxed) + bytes;
    if n.is_power_of_two() {
        tracing::warn!(
            refused = %windows::core::Error::from(refused),
            mb = bytes >> 20,
            "placed textures: no heap on the card for a host texture: made in the PC's memory, which the card reads over \
             the bus ({n} so since the start, {} MB; said at each power of two)",
            all >> 20
        );
    }
    Some(texture)
}

const IN_PC_KEY: windows::core::GUID = windows::core::GUID::from_u128(0x2b7e_4c91_d0a3_4f58_9e16_73c2_a8f5_0d44);
static IN_PC_MARK: u8 = 1;

pub(crate) fn is_in_pc(texture: &ID3D12Resource) -> bool {
    let (mut size, mut mark) = (1u32, 0u8);
    unsafe { texture.GetPrivateData(&IN_PC_KEY, &mut size, Some((&raw mut mark).cast())) }.is_ok() && mark == 1
}

pub(crate) fn in_pc() -> [u64; 2] {
    std::array::from_fn(|i| IN_PC[i].load(Relaxed))
}

pub(crate) fn tracked() -> bool {
    crate::memory::hybrid::give_back::tracks_pieces()
        || (crate::memory::card_budget::cap_may_hold() && crate::memory::hybrid::pool_sizing())
}

#[derive(Default)]
struct Pieces {
    by_texture: HashMap<usize, (usize, u64)>,
    by_heap: HashMap<usize, u64>,
    targets: std::collections::HashSet<usize>,
    sizes: HashMap<usize, u64>,
    held: HashMap<usize, windows::Win32::Graphics::Direct3D12::ID3D12Heap>,
    kept_textures: std::collections::HashSet<usize>,
    kept_by_heap: HashMap<usize, u64>,
    cold: std::collections::HashSet<usize>,
    tier_changes: HashMap<usize, bool>,
    raise: Vec<windows::Win32::Graphics::Direct3D12::ID3D12Heap>,
}

impl Pieces {
    fn retier(&mut self, heap: usize) {
        let taken = self.by_heap.get(&heap).copied().unwrap_or(0);
        let kept = self.kept_by_heap.get(&heap).copied().unwrap_or(0);
        let cold = crate::memory::card_budget::cold_heap(taken, kept, self.targets.contains(&heap));
        if taken == 0 {
            let was_cold = self.cold.remove(&heap);
            let change = self.tier_changes.remove(&heap);
            if ((was_cold && change.is_none()) || (!was_cold && change == Some(false)))
                && let Some(held) = self.held.get(&heap)
            {
                self.raise.push(held.clone());
            }
            self.kept_by_heap.remove(&heap);
            return;
        }
        if cold == self.cold.contains(&heap) {
            return;
        }
        if cold {
            self.cold.insert(heap);
        } else {
            self.cold.remove(&heap);
        }
        match self.tier_changes.get(&heap) {
            Some(&was) if was != cold => {
                self.tier_changes.remove(&heap);
            }
            _ => {
                self.tier_changes.insert(heap, cold);
            }
        }
    }
}
unsafe impl Send for Pieces {}

static PIECES: Mutex<Option<Pieces>> = Mutex::new(None);

pub(crate) fn session_counts() -> Option<(usize, usize)> {
    let pieces = PIECES.try_lock().ok()?;
    Some(pieces.as_ref().map_or((0, 0), |p| (p.by_texture.len(), p.by_heap.len())))
}

fn pieces() -> std::sync::MutexGuard<'static, Option<Pieces>> {
    PIECES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

mod mixed;
pub(super) use mixed::mixed_pieces;

pub(crate) fn piece_of(texture: &ID3D12Resource) -> Option<(usize, u64)> {
    pieces().as_ref()?.by_texture.get(&(texture.as_raw() as usize)).copied()
}

pub(crate) fn pieces_of(textures: &[usize]) -> Vec<Option<(usize, u64)>> {
    let p = pieces();
    match p.as_ref() {
        Some(p) => textures.iter().map(|t| p.by_texture.get(t).copied()).collect(),
        None => vec![None; textures.len()],
    }
}

pub(crate) fn textures_in(heap: usize) -> std::collections::HashSet<usize> {
    pieces().as_ref().map_or_else(std::collections::HashSet::new, |p| {
        p.by_texture.iter().filter(|(_, (h, _))| *h == heap).map(|(&t, _)| t).collect()
    })
}

pub(crate) fn heaps_filled() -> Vec<(usize, u64, u64)> {
    pieces().as_ref().map_or_else(Vec::new, |p| {
        p.by_heap
            .iter()
            .filter(|(heap, _)| !p.targets.contains(heap))
            .map(|(&heap, &taken)| (heap, taken, p.sizes.get(&heap).copied().unwrap_or(0)))
            .collect()
    })
}

pub(crate) fn heaps_taken() -> Vec<(u64, usize)> {
    pieces().as_ref().map_or_else(Vec::new, |p| {
        p.by_heap.iter().filter(|(heap, _)| !p.targets.contains(heap)).map(|(&heap, &taken)| (taken, heap)).collect()
    })
}

static DRAINING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn draining() -> bool {
    DRAINING.load(std::sync::atomic::Ordering::Acquire)
}

pub(crate) fn drain(heaps: &[usize]) {
    static LAST: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if last.as_slice() == heaps {
        return;
    }
    DRAINING.store(!heaps.is_empty(), std::sync::atomic::Ordering::Release);
    if crate::memory::card_budget::levels_on() {
        use crate::memory::card_budget::{Kind, LEVEL_BACK, LEVEL_DRAINED, add, level_of};
        use windows::Win32::Graphics::Direct3D12::ID3D12Pageable;
        let (lowered, raised) = {
            let p = pieces();
            let of = |list: Vec<&usize>| -> Vec<Option<ID3D12Pageable>> {
                list.into_iter()
                    .filter_map(|h| p.as_ref()?.held.get(h))
                    .filter_map(|h| h.cast::<ID3D12Pageable>().ok())
                    .map(Some)
                    .collect()
            };
            let cold = |h: &usize| p.as_ref().is_some_and(|p| p.cold.contains(h));
            (
                of(heaps.iter().filter(|h| !last.contains(*h)).collect()),
                of(last.iter().filter(|h| !heaps.contains(*h) && !cold(h)).collect()),
            )
        };
        if crate::memory::host_pools::set_level(&lowered, level_of(Kind::StreamedDrained, false)) {
            add(LEVEL_DRAINED, lowered.len() as u64);
        }
        if crate::memory::host_pools::set_level(&raised, level_of(Kind::StreamedLive, false)) {
            add(LEVEL_BACK, raised.len() as u64);
        }
    }
    last.clear();
    last.extend_from_slice(heaps);
    let raw: Vec<*mut c_void> = heaps.iter().take(4).map(|&h| h as *mut c_void).collect();
    unsafe { kelvaroq_d3d12ma_drain(raw.as_ptr(), raw.len() as u32) };
}

pub(crate) fn taken_in(heaps: &[usize]) -> Vec<u64> {
    let p = pieces();
    heaps.iter().map(|h| p.as_ref().and_then(|p| p.by_heap.get(h)).copied().unwrap_or(0)).collect()
}

fn track(texture: &ID3D12Resource, heap: usize, bytes: u64, target: bool) {
    let key = texture.as_raw() as usize;
    {
        let mut p = pieces();
        let p = p.get_or_insert_with(Pieces::default);
        p.by_texture.insert(key, (heap, bytes));
        *p.by_heap.entry(heap).or_default() += bytes;
        if target {
            p.targets.insert(heap);
        }
        p.sizes.entry(heap).or_insert_with(|| {
            let raw = heap as *mut c_void;
            unsafe { windows::Win32::Graphics::Direct3D12::ID3D12Heap::from_raw_borrowed(&raw) }
                .map_or(0, |h| unsafe { h.GetDesc() }.SizeInBytes)
        });
        if crate::memory::card_budget::tiers_on() {
            p.retier(heap);
        }
        if crate::memory::card_budget::levels_on() && !p.held.contains_key(&heap) {
            let raw = heap as *mut c_void;
            if let Some(held) =
                unsafe { windows::Win32::Graphics::Direct3D12::ID3D12Heap::from_raw_borrowed(&raw) }.cloned()
            {
                p.held.insert(heap, held);
            }
        }
    }
    let tag = Box::into_raw(Box::new(Tag { methods: &METHODS, refs: AtomicU32::new(1), key, heap, bytes }));
    let unknown = unsafe { windows::core::IUnknown::from_raw(tag.cast()) };
    let _ = unsafe { texture.SetPrivateDataInterface(&TAG_KEY, &unknown) };
}

pub(crate) fn kept(texture: &ID3D12Resource, kept: bool) {
    if !crate::memory::card_budget::tiers_on() {
        return;
    }
    let key = texture.as_raw() as usize;
    let mut p = pieces();
    let Some(p) = p.as_mut() else { return };
    let Some(&(heap, bytes)) = p.by_texture.get(&key) else { return };
    let changed = if kept { p.kept_textures.insert(key) } else { p.kept_textures.remove(&key) };
    if !changed {
        return;
    }
    let by = p.kept_by_heap.entry(heap).or_default();
    *by = if kept { by.saturating_add(bytes) } else { by.saturating_sub(bytes) };
    p.retier(heap);
}

static TIERS_SET: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn tiers_counts() -> [u64; 3] {
    let cold = pieces().as_ref().map_or(0, |p| p.cold.len() as u64);
    [TIERS_SET[0].load(Relaxed), TIERS_SET[1].load(Relaxed), cold]
}

pub(crate) fn apply_tiers() {
    if !crate::memory::card_budget::tiers_on() {
        return;
    }
    use windows::Win32::Graphics::Direct3D12::ID3D12Pageable;
    let (lowered, raised) = {
        let mut p = pieces();
        let Some(p) = p.as_mut() else { return };
        if p.tier_changes.is_empty() && p.raise.is_empty() {
            return;
        }
        let changes = std::mem::take(&mut p.tier_changes);
        let (mut lowered, mut raised) = (Vec::new(), Vec::new());
        for heap in std::mem::take(&mut p.raise) {
            raised.push(heap.cast::<ID3D12Pageable>().ok());
        }
        for (heap, cold) in changes {
            let Some(pageable) = p.held.get(&heap).and_then(|h| h.cast::<ID3D12Pageable>().ok()) else { continue };
            if cold {
                lowered.push(Some(pageable));
            } else {
                raised.push(Some(pageable));
            }
        }
        (lowered, raised)
    };
    use crate::memory::card_budget::{Kind, level_of};
    if crate::memory::host_pools::set_level(&lowered, level_of(Kind::StreamedCold, true)) {
        TIERS_SET[0].fetch_add(lowered.len() as u64, Relaxed);
    }
    if crate::memory::host_pools::set_level(&raised, level_of(Kind::StreamedLive, true)) {
        TIERS_SET[1].fetch_add(raised.len() as u64, Relaxed);
    }
}

const TAG_KEY: windows::core::GUID = windows::core::GUID::from_u128(0x6f1d_93a2_47be_4c05_8e21_b7a4_0c59_d6e3);

#[repr(C)]
struct Tag {
    methods: &'static Methods,
    refs: AtomicU32,
    key: usize,
    heap: usize,
    bytes: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const windows::core::GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Tag::query, add_ref: Tag::add_ref, release: Tag::release };

impl Tag {
    unsafe extern "system" fn query(this: *mut c_void, iid: *const windows::core::GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        unsafe {
            if !iid.is_null() && *iid == windows::core::IUnknown::IID {
                Tag::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        unsafe { &*this.cast::<Tag>() }.refs.fetch_add(1, Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        let left = unsafe { &*this.cast::<Tag>() }.refs.fetch_sub(1, std::sync::atomic::Ordering::AcqRel) - 1;
        if left == 0 {
            let tag = unsafe { Box::from_raw(this.cast::<Tag>()) };
            let mut p = pieces();
            if let Some(p) = p.as_mut() {
                if p.by_texture.get(&tag.key) == Some(&(tag.heap, tag.bytes)) {
                    p.by_texture.remove(&tag.key);
                    if p.kept_textures.remove(&tag.key)
                        && let Some(kept) = p.kept_by_heap.get_mut(&tag.heap)
                    {
                        *kept = kept.saturating_sub(tag.bytes);
                    }
                }
                let tiers = crate::memory::card_budget::tiers_on();
                if let Some(taken) = p.by_heap.get_mut(&tag.heap) {
                    *taken = taken.saturating_sub(tag.bytes);
                    let gone = *taken == 0;
                    if gone {
                        p.by_heap.remove(&tag.heap);
                        p.targets.remove(&tag.heap);
                        p.sizes.remove(&tag.heap);
                    }
                    if tiers {
                        p.retier(tag.heap);
                    }
                    if gone {
                        p.held.remove(&tag.heap);
                    }
                }
            }
        }
        left
    }
}

pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    unsafe { kelvaroq_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    unsafe {
        kelvaroq_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        kelvaroq_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}
