// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

mod placed_guard;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Pool {
    Streamed = 0,
    Textures,
    Copies,
    FedHeap,
    Geometry,
    RayTracing,
    Bind,
    FrameGen,
    Sharpen,
    Upload,
    ReadBack,
    Diagnostics,
    AliasPool,
}

pub(crate) const POOLS: [Pool; 13] = [
    Pool::Streamed,
    Pool::Textures,
    Pool::Copies,
    Pool::FedHeap,
    Pool::Geometry,
    Pool::RayTracing,
    Pool::Bind,
    Pool::FrameGen,
    Pool::Sharpen,
    Pool::Upload,
    Pool::ReadBack,
    Pool::Diagnostics,
    Pool::AliasPool,
];
const N: usize = POOLS.len();

impl Pool {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Pool::Streamed => "streamed textures",
            Pool::Textures => "texture objects",
            Pool::Copies => "title memory copies",
            Pool::FedHeap => "fed graphics heap",
            Pool::Geometry => "geometry pieces",
            Pool::RayTracing => "ray tracing",
            Pool::Bind => "bind scratch, tables",
            Pool::FrameGen => "frame generation",
            Pool::Sharpen => "sharpening",
            Pool::Upload => "upload, staging",
            Pool::ReadBack => "read-backs",
            Pool::Diagnostics => "diagnostics",
            Pool::AliasPool => "alias pool, shared",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Place {
    Card = 0,
    Pc = 1,
}

pub(crate) fn place_of(heap: &D3D12_HEAP_PROPERTIES) -> Place {
    match heap.Type {
        D3D12_HEAP_TYPE_DEFAULT | D3D12_HEAP_TYPE_GPU_UPLOAD => Place::Card,
        D3D12_HEAP_TYPE_CUSTOM if heap.MemoryPoolPreference == D3D12_MEMORY_POOL_L1 => Place::Card,
        _ => Place::Pc,
    }
}

static BYTES: [[AtomicU64; 2]; N] = [const { [const { AtomicU64::new(0) }; 2] }; N];
static HEAPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static IN_HEAPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static UNTAGGED: AtomicU64 = AtomicU64::new(0);
static GPU_UPLOAD: AtomicU64 = AtomicU64::new(0);

fn add(pool: Pool, place: Place, bytes: u64) {
    BYTES[pool as usize][place as usize].fetch_add(bytes, Ordering::Relaxed);
}

fn sub(pool: usize, place: usize, bytes: u64) {
    BYTES[pool][place].fetch_sub(bytes, Ordering::Relaxed);
}

pub(crate) fn committed(pool: Pool, heap: &D3D12_HEAP_PROPERTIES, resource: &ID3D12Resource) {
    let desc = unsafe { resource.GetDesc() };
    let bytes = if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        desc.Width.next_multiple_of(64 << 10)
    } else {
        let Some(host) = crate::host::host() else { return };
        unsafe { host.device.GetResourceAllocationInfo(0, &[desc]).SizeInBytes }
    };
    let place = place_of(heap);
    let upload = matches!(heap.Type, D3D12_HEAP_TYPE_UPLOAD | D3D12_HEAP_TYPE_GPU_UPLOAD);
    tag(resource, pool, place, bytes, upload, heap.Type == D3D12_HEAP_TYPE_GPU_UPLOAD);
    let ordinary = pool == Pool::Textures && desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
        && (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 == 0;
    prioritize_as(resource, place, Some(pool), ordinary);
}

pub(crate) fn heap(pool: Pool, heap: &ID3D12Heap) {
    let desc = unsafe { heap.GetDesc() };
    let place = place_of(&desc.Properties);
    let card_upload = desc.Properties.Type == D3D12_HEAP_TYPE_GPU_UPLOAD;
    tag(heap, pool, place, desc.SizeInBytes, false, card_upload);
    prioritize_as(heap, place, Some(pool), false);
}

pub(crate) fn heap_of_pieces(place: Place, bytes: u64) {
    HEAPS[place as usize].fetch_add(bytes, Ordering::Relaxed);
}

pub(crate) fn heap_of_pieces_gone(place: Place, bytes: u64) {
    HEAPS[place as usize].fetch_sub(bytes, Ordering::Relaxed);
}

pub(crate) fn gpu_upload(bytes: u64, made: bool) {
    if made {
        GPU_UPLOAD.fetch_add(bytes, Ordering::Relaxed);
    } else {
        GPU_UPLOAD.fetch_sub(bytes, Ordering::Relaxed);
    }
}

pub(crate) fn piece(pool: Pool, place: Place, bytes: u64) {
    add(pool, place, bytes);
    IN_HEAPS[place as usize].fetch_add(bytes, Ordering::Relaxed);
}

pub(crate) fn piece_back(pool: Pool, place: Place, bytes: u64) {
    sub(pool as usize, place as usize, bytes);
    IN_HEAPS[place as usize].fetch_sub(bytes, Ordering::Relaxed);
}

fn tag(
    object: &ID3D12Object,
    pool: Pool,
    place: Place,
    bytes: u64,
    upload: bool,
    card_upload: bool,
) {
    let upload = upload && crate::memory::heaps::tracking();
    let tag = Box::into_raw(Box::new(Tag {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        place,
        bytes,
        upload,
        card_upload,
    }));
    let unknown = unsafe { IUnknown::from_raw(tag.cast()) };
    add(pool, place, bytes);
    if card_upload {
        GPU_UPLOAD.fetch_add(bytes, Ordering::Relaxed);
    }
    if upload {
        crate::memory::heaps::dedicated(bytes);
    }
    if let Err(e) = unsafe { object.SetPrivateDataInterface(&KEY, &unknown) } {
        // `unknown` goes here and takes the bytes out again.
        if UNTAGGED.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::warn!(error = %e, pool = pool.name(), bytes, "memory account: a host object takes no private data and is not counted (said once; counted)");
        }
    }
}

static PRIORITY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn prioritize(object: &impl Interface, place: Place) {
    prioritize_as(object, place, None, false);
}

pub(crate) fn small_priorities() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if !crate::memory::ballast::small_card() {
        return false;
    }
    *ON.get_or_init(|| {
        crate::memory::hybrid::residency_priority()
            && !std::env::var("KELVAROQ_SMALL_CARD_PRIORITY").is_ok_and(|s| s.trim() == "0")
    })
}

fn small_priority(pool: Option<Pool>, ordinary: bool) -> Option<D3D12_RESIDENCY_PRIORITY> {
    match pool {
        Some(Pool::Streamed) => Some(D3D12_RESIDENCY_PRIORITY_NORMAL),
        Some(Pool::Textures) if ordinary => Some(D3D12_RESIDENCY_PRIORITY_NORMAL),
        None | Some(Pool::FedHeap) => Some(D3D12_RESIDENCY_PRIORITY_HIGH),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn smallcard_priorities_keep_card_heaps_above_textures() {
    assert_eq!(small_priority(None, false), Some(D3D12_RESIDENCY_PRIORITY_HIGH));
    assert_eq!(small_priority(Some(Pool::FedHeap), false), Some(D3D12_RESIDENCY_PRIORITY_HIGH));
    assert_eq!(small_priority(Some(Pool::Textures), true), Some(D3D12_RESIDENCY_PRIORITY_NORMAL));
    assert_eq!(small_priority(Some(Pool::Streamed), false), Some(D3D12_RESIDENCY_PRIORITY_NORMAL));
    for pool in [Pool::Textures, Pool::FrameGen, Pool::AliasPool] {
        assert_eq!(small_priority(Some(pool), false), None);
    }
}

fn priority_of(pool: Option<Pool>, ordinary: bool) -> D3D12_RESIDENCY_PRIORITY {
    use crate::memory::card_budget::{Kind, LEVEL_MIDDLE, LEVEL_TOP, Level, add, level_of, levels_on, tiers_on};
    if small_priorities() && let Some(priority) = small_priority(pool, ordinary) {
        return priority;
    }
    if !levels_on() {
        return D3D12_RESIDENCY_PRIORITY_HIGH;
    }
    let level = level_of(Kind::Pool(pool), tiers_on());
    match level {
        Level::Top => add(LEVEL_TOP, 1),
        Level::Middle => add(LEVEL_MIDDLE, 1),
        _ => {}
    }
    D3D12_RESIDENCY_PRIORITY(level.priority() as i32)
}

fn prioritize_as(object: &impl Interface, place: Place, pool: Option<Pool>, ordinary: bool) {
    if place != Place::Card || !crate::memory::hybrid::residency_priority() {
        return;
    }
    let (Some(device), Ok(pageable)) = (device1(), object.cast::<ID3D12Pageable>()) else {
        PRIORITY[1].fetch_add(1, Ordering::Relaxed);
        return;
    };
    let objects = [Some(pageable)];
    let priorities = [priority_of(pool, ordinary)];
    let outcome = placed_guard::set(device, &objects, &priorities);
    match outcome.result {
        None => {}
        Some(Ok(())) => {
            if PRIORITY[0].fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::info!(
                    "residency priority: the layer's memory on the card is kept resident ahead of the streamed textures \
                     (KELVAROQ_RESIDENCY_PRIORITY)"
                );
            }
        }
        Some(Err(e)) => {
            if PRIORITY[1].fetch_add(1, Ordering::Relaxed) == 0 {
                tracing::warn!(error = %e, "residency priority: the system refused a priority (said once; counted)");
            }
        }
    }
}

static LOWERED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn cold_tier() -> D3D12_RESIDENCY_PRIORITY {
    let level = if crate::memory::card_budget::pressure::on() {
        crate::memory::card_budget::level_of(crate::memory::card_budget::Kind::ColdCopy, false)
    } else {
        crate::memory::card_budget::Level::Normal
    };
    D3D12_RESIDENCY_PRIORITY(level.priority() as i32)
}

pub(crate) fn cold_priority(object: &impl Interface, high: bool) -> bool {
    let Ok(pageable) = object.cast::<ID3D12Pageable>() else {
        return false;
    };
    cold_priorities_of(&[Some(pageable)], high)
}

pub(crate) fn cold_priorities_of(objects: &[Option<ID3D12Pageable>], high: bool) -> bool {
    if objects.is_empty() || !crate::memory::hybrid::residency_priority() {
        return false;
    }
    let Some(device) = device1() else {
        return false;
    };
    let warm = if crate::memory::card_budget::levels_on() {
        D3D12_RESIDENCY_PRIORITY(crate::memory::card_budget::Level::Middle.priority() as i32)
    } else {
        D3D12_RESIDENCY_PRIORITY_HIGH
    };
    let priorities = vec![if high { warm } else { cold_tier() }; objects.len()];
    let outcome = placed_guard::set(device, objects, &priorities);
    let took = outcome.took();
    if took {
        LOWERED[usize::from(high)].fetch_add(outcome.kept as u64, Ordering::Relaxed);
    }
    took
}

pub(crate) fn set_level(objects: &[Option<ID3D12Pageable>], level: crate::memory::card_budget::Level) -> bool {
    if objects.is_empty() || !crate::memory::hybrid::residency_priority() {
        return false;
    }
    let Some(device) = device1() else {
        return false;
    };
    let priorities = vec![D3D12_RESIDENCY_PRIORITY(level.priority() as i32); objects.len()];
    placed_guard::set(device, objects, &priorities).took()
}

pub(crate) fn cold_priorities() -> [u64; 2] {
    std::array::from_fn(|i| LOWERED[i].load(Ordering::Relaxed))
}

pub(crate) fn device1() -> Option<&'static ID3D12Device1> {
    static DEVICE1: OnceLock<Option<ID3D12Device1>> = OnceLock::new();
    if let Some(device) = DEVICE1.get() {
        return device.as_ref();
    }
    let host = crate::host::host()?;
    DEVICE1.get_or_init(|| host.device.cast::<ID3D12Device1>().ok()).as_ref()
}

pub(crate) fn log_priorities() {
    tracing::info!(
        "residency priorities: high priority given to {} objects on the card since the start ({} refused, {} placed buffers kept out)",
        PRIORITY[0].load(Ordering::Relaxed),
        PRIORITY[1].load(Ordering::Relaxed),
        placed_guard::removed()
    );
}

fn priority_text() -> String {
    if !crate::memory::hybrid::residency_priority() {
        return String::new();
    }
    format!(
        "; high residency priority given to {} objects on the card ({} refused)",
        PRIORITY[0].load(Ordering::Relaxed),
        PRIORITY[1].load(Ordering::Relaxed)
    )
}

#[repr(C)]
struct Tag {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: Pool,
    place: Place,
    bytes: u64,
    upload: bool,
    card_upload: bool,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods { query: Tag::query, add_ref: Tag::add_ref, release: Tag::release };

const KEY: GUID = GUID::from_u128(0x2b7e_41c9_d305_4a86_b1f2_6c0e_93a5_d71b);

impl Tag {
    unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Tag::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        unsafe { &*this.cast::<Tag>() }.refs.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        let left = unsafe { &*this.cast::<Tag>() }.refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            let tag = unsafe { Box::from_raw(this.cast::<Tag>()) };
            sub(tag.pool as usize, tag.place as usize, tag.bytes);
            if tag.upload {
                crate::memory::heaps::dedicated_back(tag.bytes);
            }
            if tag.card_upload {
                GPU_UPLOAD.fetch_sub(tag.bytes, Ordering::Relaxed);
            }
        }
        left
    }
}

pub(crate) struct Account {
    pub(crate) pools: [[u64; 2]; N],
    pub(crate) free: [u64; 2],
    pub(crate) streamed_free: u64,
    pub(crate) gpu_upload: u64,
}

impl Account {
    pub(crate) fn total(&self, place: Place) -> u64 {
        self.pools.iter().map(|p| p[place as usize]).sum::<u64>() + self.free[place as usize]
    }

    pub(crate) fn largest(&self, place: Place) -> Vec<(Pool, u64)> {
        let mut pools: Vec<(Pool, u64)> =
            POOLS.iter().map(|&p| (p, self.pools[p as usize][place as usize])).filter(|&(_, b)| b > 0).collect();
        pools.sort_by_key(|&(_, b)| std::cmp::Reverse(b));
        pools
    }
}

pub(crate) fn now() -> Account {
    let mut pools = [[0u64; 2]; N];
    for (p, bytes) in pools.iter_mut().zip(&BYTES) {
        *p = [0, 1].map(|i| bytes[i].load(Ordering::Relaxed));
    }
    let free_of = |i: usize| HEAPS[i].load(Ordering::Relaxed).saturating_sub(IN_HEAPS[i].load(Ordering::Relaxed));
    let mut free = [free_of(0), free_of(1)];
    let [heaps, taken] = crate::textures::heap::bytes().unwrap_or_default();
    let streamed_free = heaps.saturating_sub(taken);
    pools[Pool::Streamed as usize][Place::Card as usize] += taken;
    free[Place::Card as usize] += streamed_free;
    let gpu_upload = GPU_UPLOAD.load(Ordering::Relaxed);
    Account { pools, free, streamed_free, gpu_upload }
}

static TITLE_WC_HEAP: AtomicU64 = AtomicU64::new(0);

pub fn title_wc_heap(allocator: usize) {
    TITLE_WC_HEAP.store(allocator as u64, Ordering::Relaxed);
}

fn title_wc_heap_use() -> Option<[u64; 3]> {
    let allocator = TITLE_WC_HEAP.load(Ordering::Relaxed) as usize;
    if allocator == 0 {
        return None;
    }
    Some([88, 48, 128].map(|at| unsafe { ((allocator + at) as *const u64).read_volatile() }))
}

static START: OnceLock<Instant> = OnceLock::new();
static OVER: AtomicBool = AtomicBool::new(false);

pub(crate) fn second() {
    crate::memory::census::start();
    START.get_or_init(Instant::now);
    crate::memory::hybrid::start();
    let groups = crate::host::host().and_then(|h| h.video_memory_groups());
    let over = groups.is_some_and(|[own, _]| own[1] > own[0])
        || crate::memory::card_budget::figures().is_some_and(|f| f.used > f.budget);
    if !over || OVER.swap(true, Ordering::Relaxed) {
        return;
    }
    if crate::memory::census::on() {
        tracing::info!("memory pools: {}", text(groups, true));
    } else {
        tracing::info!("{}", text(groups, true));
    }
}

pub(crate) fn census_text() -> String {
    text(crate::host::host().and_then(|h| h.video_memory_groups()), false)
}

fn text(groups: Option<[[u64; 4]; 2]>, passed: bool) -> String {
    let mb = |b: u64| b >> 20;
    let a = now();
    let kept = crate::textures::mips::kept_bytes();
    let list = |place: Place| {
        a.largest(place)
            .iter()
            .map(|&(p, b)| {
                if p == Pool::Streamed {
                    format!("{} {} (kept mip textures {})", p.name(), mb(b), mb(kept))
                } else {
                    format!("{} {}", p.name(), mb(b))
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let card = a.total(Place::Card);
    let ballast = crate::memory::ballast::bytes();
    let system = groups.map_or_else(
        || "the system reports no figures".to_owned(),
        |[own, shared]| {
            format!(
                "the system's count: the card's own memory in use {} of a budget of {}, the PC's shared with the card in \
                 use {} of {}; on the card and in no pool (the runtime's and the driver's, DLSS's, the swap chain, \
                 pipelines, descriptor heaps): {}{}",
                mb(own[1]),
                mb(own[0]),
                mb(shared[1]),
                mb(shared[0]),
                (own[1] as i64 - card as i64 - ballast as i64) / (1 << 20),
                if ballast > 0 { format!("; the test ballast on the card {} (left out of the line)", mb(ballast)) } else { String::new() }
            )
        },
    );
    format!(
        "the layer's memory on the host device, MB{}: on the card {}: {}; free in the layer's \
         heaps there {} (of it in the streamed textures' heaps {}){}; in the PC's memory {}: {}; \
         free in the layer's heaps there {}; {}{}{}{}",
        if passed { ", as the card's use passes its budget" } else { "" },
        mb(card),
        list(Place::Card),
        mb(a.free[0]),
        mb(a.streamed_free),
        if a.gpu_upload > 0 {
            let upload = mb(a.gpu_upload);
            format!("; the layer's upload memory there {upload} (KELVAROQ_GPU_UPLOAD_HEAPS)")
        } else {
            String::new()
        },
        mb(a.total(Place::Pc)),
        list(Place::Pc),
        mb(a.free[1]),
        system,
        match title_wc_heap_use() {
            Some([used, size, largest]) if size > 0 => format!(
                "; the title's write-combined heap: {} of {} handed out, its largest allocation {}{}",
                mb(used),
                mb(size),
                mb(largest),
                match crate::memory::wc_heap::commit_on_use::figures() {
                    Some(([now, most, outside, refused], [commits, commit_ms, decommits, decommit_ms])) => {
                        let [deferred, touches, touched, kernel] =
                            crate::memory::wc_heap::commit_on_use::touch_figures();
                        format!(
                            ", the pages of its live allocations {} (at most {}), {outside} pages committed for an \
                             access outside an allocation, {refused} commits refused, {commits:.1} commits \
                             ({commit_ms:.3} ms) and {decommits:.1} decommits ({decommit_ms:.3} ms) a frame; \
                             committed at the first touch (KELVAROQ_WC_COMMIT_ON_TOUCH): {deferred} allocations \
                             handed out uncommitted, {touches} touches committing {} MB, {} MB ahead of the \
                             kernel's writes",
                            mb(now),
                            mb(most),
                            mb(touched),
                            mb(kernel)
                        )
                    }
                    None => ", committed whole".to_owned(),
                }
            ),
            _ => String::new(),
        },
        match UNTAGGED.load(Ordering::Relaxed) {
            0 => String::new(),
            n => format!("; {n} objects not counted (they took no private data)"),
        } + &priority_text()
            + &crate::memory::card_budget::trim::text(),
        crate::memory::card_budget::line(&a, kept)
    )
}
