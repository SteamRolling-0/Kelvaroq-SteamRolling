// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

mod build_overlap;
mod compaction;
mod heap_pass;
mod position_copy;
mod safe_inputs;
mod slab_backing;
mod trace_preference;
mod unbuilt;
mod update_inputs;

use build_overlap::{Build, Scratch};
use heap_pass::lock_heap_slots_mut;

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR, s};

#[cfg(feature = "diagnostics")]
use crate::diag::picked_slots::read_guest_value;
use crate::diag::refresh_asks::{Ask, Who};
use crate::host::structure_access::Underlying;
use crate::host::{HostList, host, transition};
use crate::memory::sparse::{Class, Span, Sparse};

fn read_pool_size() -> u64 {
    let mb = std::env::var("KELVAROQ_RT_POSITIONS_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| (1..4096).contains(&mb))
        .unwrap_or(POSITION_POOL_DEFAULT_MB);
    mb << 20
}

const POSITION_POOL_DEFAULT_MB: u64 = 512;

const POOL_GRANULE: u64 = 1 << 20;

const BLOCK_GRANULE: u64 = 64 << 10;

pub(crate) const SLOT_POOL: u8 = 254;
pub(crate) const SLOT_INSTANCES: u8 = kelvaroq_shader::emit::sites::SLOT_RTAS;

pub(crate) fn instances_view(slot: u8) -> Option<usize> {
    let k = slot.checked_sub(SLOT_INSTANCES)?;
    (k < kelvaroq_shader::emit::sites::RTAS_VIEWS).then_some(usize::from(k))
}

pub(crate) fn is_positions_slot(slot: u8) -> bool {
    slot == SLOT_POOL || instances_view(slot).is_some()
}

const NO_POSITION_COPY: u32 = u32::MAX;

struct RtState {
    device: ID3D12Device5,
    decode: Kernel,
    positions: Kernel,
    safe: Option<safe_inputs::Kernels>,
    empty: ID3D12Resource,
    counts: ID3D12Resource,
    #[cfg(feature = "diagnostics")]
    counts_data: usize,
    copies: PositionStore,
}

struct PositionStore {
    _pool: ID3D12Resource,
    gpu: u64,
    triangles: Kernel,
    copy: Kernel,
    instances: Kernel,
}

unsafe impl Send for RtState {}
unsafe impl Sync for RtState {}

static RT_STATE: OnceLock<Option<RtState>> = OnceLock::new();

pub(crate) static REHYDRATED: AtomicU64 = AtomicU64::new(0);

static RT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn configure(on: bool) {
    RT_REQUESTED.store(on, Ordering::Relaxed);
}

fn query_rt_tier(device: &ID3D12Device) -> i32 {
    crate::raytracing::absent::device_tier(device)
}

pub(crate) fn queries() -> bool {
    *QUERY_SUPPORT.get_or_init(|| {
        let tier = host().map_or(0, |h| query_rt_tier(&h.device));
        let wanted = RT_REQUESTED.load(Ordering::Relaxed);
        let on = wanted && tier >= D3D12_RAYTRACING_TIER_1_1.0;
        crate::pipeline::translator::set_host_queries(on);
        if wanted && !on && crate::platform::compat::active() {
            log_unavailable();
        }
        if !on {
            tracing::info!(
                tier = format_args!("{}.{}", tier / 10, tier % 10),
                by_settings = !wanted,
                "host ray tracing: none, the programs that walk the title's structures are translated with node tests \
                 that miss (no host ray query, no replacement that traces): they run, nothing is dropped"
            );
        }
        on
    })
}

static QUERY_SUPPORT: OnceLock<bool> = OnceLock::new();

pub fn title_shadows_off() -> bool {
    !RT_REQUESTED.load(Ordering::Relaxed)
        || QUERY_SUPPORT.get() == Some(&false)
        || (crate::raytracing::absent::on() && crate::raytracing::absent::device_lacks_queries())
}

pub fn title_structures_unused() -> bool {
    crate::raytracing::absent::lowers_structures() && title_shadows_off()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    On,
    OffBySettings,
    BelowTier11(i32),
    SetupFailed,
    NotAsked,
}

pub fn standing() -> Standing {
    if !RT_REQUESTED.load(Ordering::Relaxed) {
        return Standing::OffBySettings;
    }
    let Some(tier) = device_tier() else {
        return Standing::NotAsked;
    };
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        return Standing::BelowTier11(tier);
    }
    match RT_STATE.get() {
        Some(None) => Standing::SetupFailed,
        _ => Standing::On,
    }
}

pub fn requested() -> bool {
    RT_REQUESTED.load(Ordering::Relaxed)
}

fn unavailable(compat: bool, state: impl FnOnce() -> Standing) -> bool {
    compat && matches!(state(), Standing::SetupFailed | Standing::BelowTier11(_))
}

pub(crate) fn requested_but_off() -> bool {
    unavailable(crate::platform::compat::active(), standing)
}

fn log_unavailable() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::warn!(
            "Host compatibility: host ray tracing requested but disabled for this session"
        )
    });
}

pub fn device_tier() -> Option<i32> {
    static TIER: OnceLock<i32> = OnceLock::new();
    if let Some(&tier) = TIER.get() {
        return Some(tier);
    }
    let tier = query_rt_tier(&crate::host::made()?.device);
    Some(*TIER.get_or_init(|| tier))
}

fn ensure_rt_state() -> Option<&'static RtState> {
    if !crate::raytracing::bvh::is_builder_patched() {
        return None;
    }
    RT_STATE
        .get_or_init(|| {
            let r = create_rt_state();
            if r.is_none() {
                if requested() && crate::platform::compat::active() {
                    log_unavailable();
                }
                tracing::warn!(
                    "host ray tracing: off, the title's build, rehydrate and copy calls make no structures, and the \
                     dispatches of the programs translated with host queries are dropped"
                );
            }
            r
        })
        .as_ref()
}

fn peek_rt_state() -> Option<&'static RtState> {
    RT_STATE.get().and_then(Option::as_ref)
}

fn create_rt_state() -> Option<RtState> {
    let _zone = kelvaroq_tracy::zone!("ray tracing: set-up");
    if !RT_REQUESTED.load(Ordering::Relaxed) {
        tracing::info!("host ray tracing: off by the settings (graphics.json ray_tracing_mode)");
        return None;
    }
    let host = host()?;
    let tier = query_rt_tier(&host.device);
    RT_TIER.store(tier as u64, Ordering::Relaxed);
    tracing::info!(tier = format_args!("{}.{}", tier / 10, tier % 10), "host ray tracing: the device's ray-tracing tier");
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        tracing::warn!("host ray tracing: needs tier 1.1 (inline ray queries, the tier-1.1 vertex formats)");
        return None;
    }
    let device = host.device.cast::<ID3D12Device5>().ok()?;
    let decode = compile_kernel(&host.device, "packed indices", DECODE, &PACKED_LAYOUT)?;
    let positions = compile_kernel(&host.device, "quantised positions", POSITIONS, &DECODE_LAYOUT)?;
    let safe = safe_inputs::arm(&host.device);
    let size = read_pool_size();
    let Some(copies) = create_position_store(&host.device, size) else {
        tracing::warn!(
            mb = size >> 20,
            "host ray tracing: the positions' pool or passes could not be made (its size: KELVAROQ_RT_POSITIONS_MB)"
        );
        return None;
    };
    let announce = || {
        tracing::info!(
            mb = size >> 20,
            "host ray tracing: on, the triangles' positions are copied into a pool"
        );
    };
    let compat = crate::platform::compat::active();
    if !compat {
        announce();
    }
    let memory = CountsMemory::from_env();
    let bytes = u64::from(COUNTER_BUFFER_DWORDS) * 4;
    crate::diag::objects_made::at(memory.what(), bytes);
    let (counts, data) = match make_counts(&host.device, memory, bytes) {
        Ok(made) => made,
        Err(e) => {
            tracing::warn!(error = %e, bytes, memory = memory.what(), "host ray tracing: no counts buffer");
            return None;
        }
    };
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::RayTracing, &memory.heap(), &counts);
    crate::host::note_buffer(memory.what(), &counts, bytes);
    crate::host::name(&counts, || "host ray tracing counts".into());
    tracing::info!(
        memory = memory.what(),
        bytes,
        "host ray tracing: the shaders' counts buffer (KELVAROQ_RT_COUNTS_MEMORY=card or shared)"
    );
    #[cfg(not(feature = "diagnostics"))]
    let _ = data;
    let empty = build_empty_tlas(host, &device)?;
    if compat {
        announce();
    }
    Some(RtState {
        device,
        decode,
        positions,
        safe,
        empty,
        counts,
        #[cfg(feature = "diagnostics")]
        counts_data: data as usize,
        copies,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CountsMemory {
    Card,
    Shared,
}

impl CountsMemory {
    fn from_setting(value: Option<&str>, diagnostics: bool) -> Self {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("card") => Self::Card,
            Some("shared") => Self::Shared,
            _ if diagnostics => Self::Shared,
            _ => Self::Card,
        }
    }

    fn from_env() -> Self {
        Self::from_setting(std::env::var("KELVAROQ_RT_COUNTS_MEMORY").ok().as_deref(), cfg!(feature = "diagnostics"))
    }

    fn heap(self) -> D3D12_HEAP_PROPERTIES {
        match self {
            Self::Card => D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Self::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        }
    }

    fn what(self) -> &'static str {
        match self {
            Self::Card => "ray tracing counts in the card's memory",
            Self::Shared => "ray tracing counts in system memory",
        }
    }
}

fn make_counts(device: &ID3D12Device, memory: CountsMemory, bytes: u64) -> windows::core::Result<(ID3D12Resource, *mut u8)> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    unsafe {
        device.CreateCommittedResource(&memory.heap(), D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)?;
    }
    let buffer = made.ok_or_else(windows::core::Error::empty)?;
    if memory == CountsMemory::Card {
        return Ok((buffer, std::ptr::null_mut()));
    }
    let mut data = std::ptr::null_mut();
    unsafe {
        buffer.Map(0, None, Some(&mut data))?;
        std::ptr::write_bytes(data.cast::<u8>(), 0, bytes as usize);
    }
    Ok((buffer, data.cast()))
}

fn create_position_store(device: &ID3D12Device, size: u64) -> Option<PositionStore> {
    let triangles = compile_kernel(device, "triangle positions", TRIANGLES, &TRIANGLES_LAYOUT)?;
    let copy = position_copy::make(device, crate::platform::compat::active())?;
    let instances = compile_kernel(device, "instances with their copies", INSTANCES, &INSTANCES_LAYOUT)?;
    const WHAT: &str = "ray tracing positions' pool";
    let sparse = Sparse::new(size, POOL_GRANULE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, Class::Positions);
    let pool = match &sparse {
        Some(s) => {
            crate::host::note_buffer(WHAT, s.resource(), size);
            s.resource().clone()
        }
        None => {
            crate::memory::sparse::whole(Class::Positions);
            create_rt_buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, WHAT)?
        }
    };
    crate::host::name(&pool, || "host ray tracing: the positions' pool".into());
    let gpu = unsafe { pool.GetGPUVirtualAddress() };
    *lock_allocator() = Some(PositionAllocator::new(size, sparse));
    Some(PositionStore { _pool: pool, gpu, triangles, copy, instances })
}

const SITE_COUNTER_DWORDS: u32 = kelvaroq_shader::emit::sites::SAMPLES_AT + kelvaroq_shader::emit::sites::SAMPLES;

pub(crate) const POSITION_COUNTS_AT: u32 = 34000 / 4;
const POSITION_COUNTER_DWORDS: u32 = 16;
const _: () = assert!(SITE_COUNTER_DWORDS <= POSITION_COUNTS_AT);

const COUNTER_BUFFER_DWORDS: u32 = POSITION_COUNTS_AT + POSITION_COUNTER_DWORDS;

pub(crate) struct Range {
    at: u64,
    len: u64,
    triangles: u64,
    array: bool,
    span: Option<Span>,
}

impl Drop for Range {
    fn drop(&mut self) {
        if let Some(p) = lock_allocator().as_mut() {
            p.give(self);
        }
    }
}

struct FreeList(BTreeMap<u64, u64>);

impl FreeList {
    fn new(len: u64) -> FreeList {
        FreeList(BTreeMap::from([(0, len)]))
    }

    fn take(&mut self, len: u64) -> Option<u64> {
        let (&at, &free) = self.0.iter().find(|e| *e.1 >= len)?;
        self.0.remove(&at);
        if free > len {
            self.0.insert(at + len, free - len);
        }
        Some(at)
    }

    fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut n) = (at, len);
        if let Some((&before, &l)) = self.0.range(..at).next_back()
            && before + l == at
        {
            self.0.remove(&before);
            from = before;
            n += l;
        }
        if let Some(l) = self.0.remove(&(at + len)) {
            n += l;
        }
        self.0.insert(from, n);
    }
}

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
struct PositionAllocator {
    size: u64,
    sparse: Option<Arc<Sparse>>,
    free: FreeList,
    used: u64,
    most: u64,
    copies: u64,
    copy_bytes: u64,
    triangles: u64,
    arrays: u64,
    array_bytes: u64,
}

impl PositionAllocator {
    fn new(size: u64, sparse: Option<Arc<Sparse>>) -> PositionAllocator {
        PositionAllocator {
            size,
            sparse,
            free: FreeList::new(size),
            used: 0,
            most: 0,
            copies: 0,
            copy_bytes: 0,
            triangles: 0,
            arrays: 0,
            array_bytes: 0,
        }
    }

    fn take(&mut self, len: u64, triangles: u64, array: bool) -> Option<Range> {
        let at = self.free.take(len)?;
        self.used += len;
        self.most = self.most.max(self.used);
        if array {
            self.arrays += 1;
            self.array_bytes += len;
        } else {
            self.copies += 1;
            self.copy_bytes += len;
            self.triangles += triangles;
        }
        Some(Range { at, len, triangles, array, span: None })
    }

    fn give(&mut self, r: &Range) {
        self.free.give(r.at, r.len);
        self.used -= r.len;
        if r.array {
            self.arrays -= 1;
            self.array_bytes -= r.len;
        } else {
            self.copies -= 1;
            self.copy_bytes -= r.len;
            self.triangles -= r.triangles;
        }
    }
}

static POSITION_ALLOCATOR: Mutex<Option<PositionAllocator>> = Mutex::new(None);

fn lock_allocator() -> std::sync::MutexGuard<'static, Option<PositionAllocator>> {
    POSITION_ALLOCATOR.lock().unwrap_or_else(|e| e.into_inner())
}

fn claim_pool_range(len: u64, triangles: u64, array: bool) -> Option<Arc<Range>> {
    let len = len.max(16).next_multiple_of(16);
    let (taken, sparse) = {
        let mut p = lock_allocator();
        let p = p.as_mut()?;
        (p.take(len, triangles, array), p.sparse.clone())
    };
    let r = taken.and_then(|mut r| {
        if let Some(s) = &sparse {
            r.span = Some(s.span(r.at, r.len)?);
        }
        Some(Arc::new(r))
    });
    if r.is_none() {
        POOL_TALLY[if array { PT_ARRAYS_REFUSED } else { PT_REFUSED }].fetch_add(1, Ordering::Relaxed);
    }
    r
}

fn count_triangles(d: &D3D12_RAYTRACING_GEOMETRY_DESC) -> u32 {
    let t = unsafe { d.Anonymous.Triangles };
    if t.VertexCount == 0 || t.VertexBuffer.StartAddress == 0 {
        0
    } else if t.IndexFormat == DXGI_FORMAT_UNKNOWN {
        t.VertexCount / 3
    } else {
        t.IndexCount / 3
    }
}

fn size_position_copy(geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> (u64, u64) {
    let triangles: u64 = geometries.iter().map(|g| u64::from(count_triangles(g))).sum();
    (4 * (geometries.len() as u64 + 2) + 36 * triangles, triangles)
}

const PT_WRITTEN: usize = 0;
const PT_IN_PLACE: usize = 1;
const PT_TRIANGLES: usize = 2;
const PT_REFUSED: usize = 3;
const PT_COPIED: usize = 4;
const PT_ARRAYS: usize = 5;
const PT_ARRAYS_REFUSED: usize = 6;
#[cfg(feature = "diagnostics")]
const PT_WITH: usize = 7;
#[cfg(feature = "diagnostics")]
const PT_WITHOUT: usize = 8;
const PT_ARRAYS_MOVED: usize = 9;
static POOL_TALLY: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

fn build_empty_tlas(host: &'static crate::host::Host, device: &ID3D12Device5) -> Option<ID3D12Resource> {
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    let structure = create_rt_buffer(
        info.ResultDataMaxSizeInBytes,
        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        "ray tracing structure",
    )?;
    let scratch =
        create_rt_buffer(info.ScratchDataSizeInBytes.max(256), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch")?;
    crate::host::name(&structure, || "host ray tracing: the empty top level".into());
    let list = host.new_list().ok()?;
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().ok()?;
    unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        l4.BuildRaytracingAccelerationStructure(&desc, None);
    }
    list.keep(&scratch);
    list.close();
    host.execute(&[&list]);
    Some(structure)
}

#[track_caller]
fn create_rt_buffer(size: u64, state: D3D12_RESOURCE_STATES, what: &'static str) -> Option<ID3D12Resource> {
    let host = host()?;
    if let Some(made) = crate::memory::heaps::buffer(
        &host.device,
        crate::memory::heaps::Kind::Card,
        crate::memory::host_pools::Pool::RayTracing,
        size.max(256).next_multiple_of(256),
        state,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    ) {
        crate::host::note_buffer(what, &made, size);
        return Some(made);
    }
    crate::diag::objects_made::at(what, size);
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(256).next_multiple_of(256),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    let r = unsafe {
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
    };
    match r {
        Ok(()) => made.inspect(|b| {
            crate::memory::host_pools::committed(crate::memory::host_pools::Pool::RayTracing, &heap, b);
            crate::host::note_buffer(what, b, size);
        }),
        Err(e) => {
            EVENTS[EV_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            tracing::warn!(error = %e, size, "host ray tracing: no buffer");
            None
        }
    }
}

static RT_TIER: AtomicU64 = AtomicU64::new(0);

const EV_BUILDS: usize = 0;
const EV_UPDATES: usize = 1;
const EV_REHYDRATES: usize = 2;
const EV_COPIES: usize = 3;
const EV_UPDATE_WITHOUT: usize = 4;
const EV_TOPS: usize = 5;
const EV_FREED: usize = 6;
const EV_FREED_OTHER: usize = 7;
const EV_COPY_WITHOUT: usize = 8;
const EV_NO_MEMORY: usize = 9;
const EV_NO_LIST: usize = 10;
const EV_IN_PLACE: usize = 11;
const EV_DECODED: usize = 12;
const EV_POSITIONS: usize = 13;
const EV_POSITION_VERTICES: usize = 14;
const EV_CALL_BUILDS: usize = 15;
const EV_CALL_REHYDRATES: usize = 16;
const EV_CALL_COPIES: usize = 17;
const EV_COMPACTED: usize = 18;
const EV_COMPACTED_FROM: usize = 19;
const EV_COMPACTED_TO: usize = 20;
const EV_COMPACT_UNFLAGGED: usize = 21;
const EV_COMPACT_UNREAD: usize = 22;
const EV_COPY_OTHER_MODE: usize = 23;
const EV_POST_ASKED: usize = 24;
const EV_POST_GIVEN: usize = 25;
const EV_POST_UNFLAGGED: usize = 26;
const EV_POST_NO_COPY: usize = 27;
const EV_POST_OTHER_TYPE: usize = 28;
const EV_POST_NO_BUFFER: usize = 29;
const EV_TRANSFORMS: usize = 30;
const EV_PREBUILD_BOTTOM: usize = 31;
const EV_PREBUILD_TOP: usize = 32;
const EV_PREBUILD_CONSOLE: usize = 33;
const EV_PREBUILD_STREAM: usize = 34;
const EV_ENDED_WITH_MEMORY: usize = 35;
const EV_ENDED_UNLEASED: usize = 36;
const EV_REHYDRATE_OVER: usize = 37;
#[cfg(feature = "diagnostics")]
const EV_NAMED_ENDED: usize = 38;
const EV_SLABS_MADE: usize = 39;
const EV_SLABS_RELEASED: usize = 40;
const EV_BLOCKS_MADE: usize = 41;
const EV_BLOCKS_RELEASED: usize = 42;
const EV_BLOCKS_TITLE: usize = 43;
const EV_LARGER: usize = 44;
const EV_UNPLACED: usize = 45;
const EV_FREED_NEITHER: usize = 46;
const EV_ASIDE: usize = 47;
const EV_SCRATCH_NONE: usize = 48;
const EV_SCRATCH_NOT_OWNED: usize = 49;
const EV_SCRATCH_SHORT: usize = 50;
const EV_SCRATCH_UNALIGNED: usize = 51;
const EV_UPDATE_RESIZED: usize = 52;
static OVERLAP_BARRIERS: AtomicU64 = AtomicU64::new(0);
const EV_REFUSED: usize = 53;
static OVERLAPS_AT_OPEN: AtomicU64 = AtomicU64::new(0);
const EV_PREBUILD_ZERO: usize = EV_REFUSED + SkipReason::ALL.len();
static EVENTS: [AtomicU64; EV_PREBUILD_ZERO + SkipReason::ALL.len()] = [const { AtomicU64::new(0) }; EV_PREBUILD_ZERO + SkipReason::ALL.len()];

const PG_BOUND_HOST: usize = 0;
const PG_BOUND_EMPTY: usize = 1;
const PG_DROPPED: usize = 2;
const PG_DROPPED_UNBUILT: usize = 3;
const PG_WALKS_BOUND: usize = 4;
static PROGRAM_TALLY: [[AtomicU64; 5]; kelvaroq_shader::emit::sites::PROGRAMS] =
    [const { [const { AtomicU64::new(0) }; 5] }; kelvaroq_shader::emit::sites::PROGRAMS];

#[cfg(feature = "diagnostics")]
static REPLACEMENT_TALLY: Mutex<Vec<(String, [u64; PG_WALKS_BOUND])>> = Mutex::new(Vec::new());

fn tally_program(hash: &str, what: usize) {
    if let Some(k) = u64::from_str_radix(hash, 16).ok().and_then(kelvaroq_shader::emit::sites::program) {
        PROGRAM_TALLY[k][what].fetch_add(1, Ordering::Relaxed);
        return;
    }
    #[cfg(feature = "diagnostics")]
    if what < PG_WALKS_BOUND {
        let mut d = REPLACEMENT_TALLY.lock().unwrap_or_else(|e| e.into_inner());
        match d.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1[what] += 1,
            None => {
                let mut n = [0; PG_WALKS_BOUND];
                n[what] = 1;
                d.push((hash.to_owned(), n));
            }
        }
    }
}
static PEAK_REHYDRATE_SCRATCH: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkipReason {
    VertexFormat,
    IndexFormat,
    Alignment,
    NoCopy,
    Procedural,
    Layout,
    Unreadable,
    Header,
    Counts,
}

impl SkipReason {
    const ALL: [SkipReason; 9] = [
        SkipReason::VertexFormat,
        SkipReason::IndexFormat,
        SkipReason::Alignment,
        SkipReason::NoCopy,
        SkipReason::Procedural,
        SkipReason::Layout,
        SkipReason::Unreadable,
        SkipReason::Header,
        SkipReason::Counts,
    ];

    #[cfg(feature = "diagnostics")]
    fn name(self) -> &'static str {
        match self {
            SkipReason::VertexFormat => "vertex format",
            SkipReason::IndexFormat => "index format",
            SkipReason::Alignment => "alignment",
            SkipReason::NoCopy => "no host copy",
            SkipReason::Procedural => "procedural",
            SkipReason::Layout => "array of pointers",
            SkipReason::Unreadable => "unreadable",
            SkipReason::Header => "format 16 header",
            SkipReason::Counts => "indices without vertices",
        }
    }

    fn index(self) -> usize {
        SkipReason::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    fn count(self) {
        EVENTS[EV_REFUSED + self.index()].fetch_add(1, Ordering::Relaxed);
    }

    fn zero(self) {
        EVENTS[EV_PREBUILD_ZERO + self.index()].fetch_add(1, Ordering::Relaxed);
    }
}

struct StructureRecord {
    resource: ID3D12Resource,
    gpu: u64,
    size: u64,
    lease: Option<Arc<SlabRange>>,
    span: Option<Arc<Span>>,
    top: bool,
    updatable: bool,
    inputs: update_inputs::Inputs,
    holds: Option<Arc<BlasKeepAlive>>,
    range: Option<Arc<Range>>,
    ranges: Option<Arc<Vec<Arc<Range>>>>,
    under: Option<Underlying>,
    compactable: bool,
    compacted: Option<(Arc<SizeReadback>, u32)>,
    updated: Option<(Arc<SizeReadback>, u32)>,
}

impl StructureRecord {
    fn qword(slot: &(Arc<SizeReadback>, u32)) -> u64 {
        unsafe { std::ptr::read_volatile(slot.0.data.cast::<u64>().add(slot.1 as usize)) }
    }

    fn compacted_size(&self) -> Option<u64> {
        let n = [&self.updated, &self.compacted].into_iter().flatten().map(Self::qword).find(|&n| n != 0)?;
        (n <= self.size).then_some(n)
    }

    fn resized(&self) -> bool {
        let written = |slot: &Option<(Arc<SizeReadback>, u32)>| slot.as_ref().map(Self::qword).filter(|&n| n != 0);
        matches!((written(&self.updated), written(&self.compacted)), (Some(update), Some(build)) if update != build)
    }
}

struct SizeReadback {
    resource: ID3D12Resource,
    data: *mut u8,
}

unsafe impl Send for SizeReadback {}
unsafe impl Sync for SizeReadback {}

unsafe impl Send for StructureRecord {}

static RECORDS: Mutex<Option<BTreeMap<u64, StructureRecord>>> = Mutex::new(None);

static SIZE_ANSWERS: Mutex<BTreeMap<u64, (Arc<SizeReadback>, usize)>> = Mutex::new(BTreeMap::new());

pub(crate) fn size_copied(l: &HostList, to: usize, from: usize, len: u64) -> bool {
    if len != 8 {
        return false;
    }
    let Some((post, at)) = SIZE_ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).get(&(from as u64)).cloned() else {
        return false;
    };
    l.defer_write(to as *mut u8, crate::submission::queue::Written::Mapped(at), 8);
    l.hold(Box::new(post));
    EVENTS[EV_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
    true
}

fn lock_records() -> std::sync::MutexGuard<'static, Option<BTreeMap<u64, StructureRecord>>> {
    RECORDS.lock().unwrap_or_else(|e| e.into_inner())
}

static BLAS_GENERATION: AtomicU64 = AtomicU64::new(1);

#[allow(clippy::type_complexity)]
fn fingerprint_blas(s: &StructureRecord) -> Option<(u64, usize, usize, Option<(u64, u32, u32)>)> {
    use windows::core::Interface;
    (!s.top).then(|| {
        (
            s.gpu,
            s.resource.as_raw() as usize,
            s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            s.span.as_ref().map(|p| p.chunks()),
        )
    })
}

fn insert_record(m: &mut BTreeMap<u64, StructureRecord>, at: u64, s: StructureRecord) {
    if s.top {
        unbuilt::built(at);
    }
    let new = fingerprint_blas(&s);
    #[cfg(feature = "diagnostics")]
    with_diag_map(&RECLAIMED_NAMES, |e| e.remove(&at));
    let old = m.insert(at, s);
    if new != old.as_ref().and_then(fingerprint_blas) {
        BLAS_GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

fn remove_record(m: &mut BTreeMap<u64, StructureRecord>, at: u64) -> Option<StructureRecord> {
    let old = m.remove(&at);
    if old.as_ref().is_some_and(|s| !s.top) {
        BLAS_GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    old
}

struct BlasSnapshot {
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Arc<BlasKeepAlive>,
    ranges: Arc<Vec<Arc<Range>>>,
    under: Underlying,
}
unsafe impl Send for BlasSnapshot {}
unsafe impl Sync for BlasSnapshot {}

static SNAPSHOTS_BUILT: AtomicU64 = AtomicU64::new(0);

static LATEST_SNAPSHOT: Mutex<Option<(u64, Arc<BlasSnapshot>)>> = Mutex::new(None);

fn snapshot_blases(pool: u64) -> Arc<BlasSnapshot> {
    let mut kept = LATEST_SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner());
    #[allow(clippy::type_complexity)]
    let (at, live): (
        u64,
        Vec<(
            u64,
            u64,
            ID3D12Resource,
            Option<Arc<Range>>,
            Option<Arc<SlabRange>>,
            Option<Arc<Span>>,
            u64,
        )>,
    ) = {
        let m = lock_records();
        let at = BLAS_GENERATION.load(Ordering::Relaxed);
        if let Some((made_at, live)) = kept.as_ref()
            && *made_at == at
        {
            return live.clone();
        }
        let live = m
            .as_ref()
            .map(|m| {
                m.iter()
                    .filter(|(_, s)| !s.top)
                    .map(|(&a, s)| {
                        (
                            a,
                            s.gpu,
                            s.resource.clone(),
                            s.range.clone(),
                            s.lease.clone(),
                            s.span.clone(),
                            s.size,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        (at, live)
    };
    let mut buffers: Vec<ID3D12Resource> = live.iter().map(|e| e.2.clone()).collect();
    buffers.sort_unstable_by_key(|r| r.as_raw() as usize);
    buffers.dedup_by_key(|r| r.as_raw() as usize);
    let leases = live.iter().filter_map(|e| e.4.clone()).collect();
    let spans = live.iter().filter_map(|e| e.5.clone()).collect();
    let under = if crate::host::structure_access::ordered() {
        let copies = live
            .iter()
            .filter_map(|e| e.3.as_ref().map(|r| (pool + r.at, r.len)));
        crate::host::structure_access::underlying(live.iter().map(|e| (e.1, e.6)).chain(copies))
    } else {
        Arc::from([])
    };
    let live = Arc::new(BlasSnapshot {
        table: live.iter().flat_map(|e| [e.0, e.1]).collect(),
        offsets: live.iter().map(|e| e.3.as_ref().map_or(NO_POSITION_COPY, |r| r.at as u32)).collect(),
        ranges: Arc::new(live.iter().filter_map(|e| e.3.clone()).collect()),
        holds: Arc::new(BlasKeepAlive { buffers, leases, spans }),
        under,
    });
    SNAPSHOTS_BUILT.fetch_add(1, Ordering::Relaxed);
    *kept = Some((at, live.clone()));
    live
}

struct BlasKeepAlive {
    #[allow(dead_code)]
    buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    leases: Vec<Arc<SlabRange>>,
    #[allow(dead_code)]
    spans: Vec<Arc<Span>>,
}
unsafe impl Send for BlasKeepAlive {}
unsafe impl Sync for BlasKeepAlive {}

struct BoxedKeepAlive(#[allow(dead_code)] Arc<BlasKeepAlive>);
unsafe impl Send for BoxedKeepAlive {}

fn attach_keep_alive(list: &HostList, holds: &Arc<BlasKeepAlive>) {
    if list.first(Arc::as_ptr(holds) as usize) {
        list.hold(Box::new(BoxedKeepAlive(holds.clone())));
    }
}

fn attach_span(list: &HostList, span: &Option<Arc<Span>>) {
    if let Some(span) = span
        && list.first(Arc::as_ptr(span) as usize)
    {
        list.hold(Box::new(span.clone()));
    }
}

fn drop_record_at(at: u64) {
    let gone = lock_records().as_mut().and_then(|m| remove_record(m, at));
    EVENTS[if gone.is_some() { EV_FREED } else { EV_FREED_OTHER }].fetch_add(1, Ordering::Relaxed);
    forget_structure(at, gone);
}

fn forget_structure(at: u64, gone: Option<StructureRecord>) {
    if let Some(old) = lock_heap_slots_mut()
        .as_mut()
        .and_then(|s| s.built.remove(&at))
    {
        crate::host::retire(old);
    }
    #[cfg(feature = "diagnostics")]
    {
        with_diag_map(&BUILD_ORIGINS, |m| m.remove(&at));
        with_diag_map(&RECENT_TLAS_INSTANCES, |m| m.remove(&at));
    }
    drop(gone);
}

pub(crate) fn released(at: usize, len: usize) {
    if peek_rt_state().is_none() || len == 0 {
        return;
    }
    let (from, to) = (at as u64, at as u64 + len as u64);
    let ended_here: Vec<(u64, StructureRecord)> = {
        let mut m = lock_records();
        let Some(m) = m.as_mut() else { return };
        let names: Vec<u64> = m.range(from..to).map(|(&a, _)| a).collect();
        names.into_iter().filter_map(|a| remove_record(m, a).map(|s| (a, s))).collect()
    };
    for (name, s) in ended_here {
        EVENTS[EV_ENDED_WITH_MEMORY].fetch_add(1, Ordering::Relaxed);
        if s.lease.is_none() {
            EVENTS[EV_ENDED_UNLEASED].fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        with_diag_map(&RECLAIMED_NAMES, |e| e.insert(name, ()));
        forget_structure(name, Some(s));
    }
}

pub(crate) fn structure(list: &HostList, title: Option<u64>, hash: &str, view: u32) -> Option<(u64, u64)> {
    #[cfg(feature = "diagnostics")]
    if let (Some(t), Some(k)) = (title, u64::from_str_radix(hash, 16).ok().and_then(kelvaroq_shader::emit::sites::program)) {
        with_diag_map(&LAST_BOUND_TLAS, |m| m.insert((k, view), t));
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = view;
    let ready = peek_rt_state();
    let Some(ready) = ready else {
        tally_program(hash, PG_DROPPED);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "host ray tracing: a program translated with ray queries is dispatched before the host side is ready \
                 (no builder call yet, the builder not hooked, or the tier refused): its dispatches are dropped until it is"
            );
        });
        return None;
    };
    let pool = ready.copies.gpu;
    let host = title.and_then(|title| {
        let records = lock_records();
        let s = records.as_ref()?.get(&title).filter(|s| s.top)?;
        note_trace(list, s, pool);
        list.keep(&s.resource);
        attach_span(list, &s.span);
        if let Some(holds) = &s.holds {
            attach_keep_alive(list, holds);
        }
        if let Some(r) = &s.ranges {
            list.hold(Box::new(r.clone()));
        }
        let array = match &s.range {
            Some(r) => {
                list.hold(Box::new(r.clone()));
                pool + r.at
            }
            None => pool,
        };
        Some((s.gpu, array))
    });
    match binding_for(title, host.is_some(), unbuilt::on()) {
        unbuilt::Binding::Built => {
            tally_program(hash, PG_BOUND_HOST);
            host
        }
        unbuilt::Binding::Dropped => {
            let at = title.unwrap_or_default();
            tally_program(hash, PG_DROPPED_UNBUILT);
            unbuilt::waits(at, hash);
            unbuilt::dropped(
                hash,
                at,
                "a top level of the title's structure memory not built yet",
            );
            None
        }
        unbuilt::Binding::Empty => {
            list.keep(&ready.empty);
            tally_program(hash, PG_BOUND_EMPTY);
            Some((unsafe { ready.empty.GetGPUVirtualAddress() }, pool))
        }
    }
}

fn binding_for(title: Option<u64>, built: bool, armed: bool) -> unbuilt::Binding {
    let inside = |at| unbuilt::within(&lock_guest_allocations().by_gpu, |b| b.len, at);
    unbuilt::choose(title, built, inside, armed)
}

fn note_trace(list: &HostList, s: &StructureRecord, pool: u64) {
    list.structure_read(s.gpu, s.size);
    if let Some(r) = &s.range {
        list.structure_read(pool + r.at, r.len);
    }
    if let Some(u) = &s.under {
        list.structure_reach(u);
    }
}

const SLAB_BYTES: u64 = 4 << 20;

const DEDICATED_SLAB_ABOVE: u64 = SLAB_BYTES / 2;

struct Slab {
    resource: ID3D12Resource,
    gpu: u64,
    len: u64,
    free: FreeList,
    used: u64,
}

struct SlabTable {
    by_id: BTreeMap<u64, Slab>,
    next: u64,
    leases: u64,
    leased: u64,
}

unsafe impl Send for SlabTable {}

static SLAB_TABLE: Mutex<SlabTable> = Mutex::new(SlabTable { by_id: BTreeMap::new(), next: 0, leases: 0, leased: 0 });

fn lock_slabs() -> std::sync::MutexGuard<'static, SlabTable> {
    SLAB_TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

struct SlabRange {
    slab: u64,
    at: u64,
    len: u64,
    resource: ID3D12Resource,
    gpu: u64,
}

unsafe impl Send for SlabRange {}

impl SlabRange {
    fn take(size: u64) -> Option<SlabRange> {
        let len = size.max(1).next_multiple_of(256);
        let mut s = lock_slabs();
        let found = if len > DEDICATED_SLAB_ABOVE {
            None
        } else {
            s.by_id.iter_mut().find_map(|(&id, b)| b.free.take(len).map(|at| (id, at)))
        };
        let (id, at) = match found {
            Some(f) => f,
            None => {
                let whole = if len > DEDICATED_SLAB_ABOVE { len } else { SLAB_BYTES };
                let (resource, _) = create_structure_buffer(whole, "ray tracing prebuilt structures", false)?;
                crate::host::name(&resource, || "host ray tracing: prebuilt structures".into());
                let gpu = unsafe { resource.GetGPUVirtualAddress() };
                let mut free = FreeList::new(whole);
                let at = free.take(len)?;
                let id = s.next;
                s.next += 1;
                s.by_id.insert(id, Slab { resource, gpu, len: whole, free, used: 0 });
                EVENTS[EV_SLABS_MADE].fetch_add(1, Ordering::Relaxed);
                (id, at)
            }
        };
        let b = s.by_id.get_mut(&id)?;
        b.used += len;
        let (resource, gpu) = (b.resource.clone(), b.gpu + at);
        s.leases += 1;
        s.leased += len;
        Some(SlabRange { slab: id, at, len, resource, gpu })
    }
}

impl Drop for SlabRange {
    fn drop(&mut self) {
        let emptied = {
            let mut s = lock_slabs();
            s.leases -= 1;
            s.leased -= self.len;
            match s.by_id.get_mut(&self.slab) {
                Some(b) => {
                    b.free.give(self.at, self.len);
                    b.used -= self.len;
                    if b.used == 0 { s.by_id.remove(&self.slab) } else { None }
                }
                None => None,
            }
        };
        if let Some(b) = emptied {
            EVENTS[EV_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::host::retire(b.resource);
        }
    }
}

#[cfg(feature = "diagnostics")]
fn tally_slabs() -> (u64, u64, usize, u64, usize) {
    let s = lock_slabs();
    let own = s.by_id.values().filter(|b| b.len != SLAB_BYTES).count();
    (s.leases, s.leased, s.by_id.len(), s.by_id.values().map(|b| b.len).sum(), own)
}

struct GuestAllocation {
    resource: ID3D12Resource,
    sparse: Option<Arc<Sparse>>,
    len: u64,
    width: u64,
    arena: bool,
}

struct GuestAllocations {
    by_gpu: BTreeMap<u64, GuestAllocation>,
    title: BTreeSet<u64>,
}

unsafe impl Send for GuestAllocations {}

static GUEST_ALLOCATIONS: Mutex<GuestAllocations> = Mutex::new(GuestAllocations { by_gpu: BTreeMap::new(), title: BTreeSet::new() });

fn lock_guest_allocations() -> std::sync::MutexGuard<'static, GuestAllocations> {
    GUEST_ALLOCATIONS.lock().unwrap_or_else(|e| e.into_inner())
}

const SET_ASIDE_LIMIT: usize = 16;

fn create_structure_buffer(size: u64, what: &'static str, reserved: bool) -> Option<(ID3D12Resource, Option<Arc<Sparse>>)> {
    const STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let mut aside = Vec::new();
    loop {
        let sparse = if reserved { Sparse::new(size, BLOCK_GRANULE, STATE, Class::Structures) } else { None };
        let made = match sparse {
            Some(s) => {
                crate::host::note_buffer(what, s.resource(), size);
                (s.resource().clone(), Some(s))
            }
            None => {
                if reserved {
                    crate::memory::sparse::whole(Class::Structures);
                }
                (create_rt_buffer(size, STATE, what)?, None)
            }
        };
        let (gpu, width) = unsafe { (made.0.GetGPUVirtualAddress(), made.0.GetDesc().Width) };
        if !crate::memory::pager::meets_window(gpu, width) {
            return Some(made);
        }
        EVENTS[EV_ASIDE].fetch_add(1, Ordering::Relaxed);
        if aside.len() >= SET_ASIDE_LIMIT {
            tracing::warn!(
                tries = SET_ASIDE_LIMIT + 1,
                size,
                "host ray tracing: every structure buffer made met streamed memory's address range; none is made"
            );
            return None;
        }
        aside.push(made);
    }
}

pub(crate) fn create_guest_allocation(size: u64, title: impl FnOnce(u64) -> u64) -> u64 {
    if ensure_rt_state().is_none() {
        return title(size);
    }
    let Some((resource, sparse)) = create_structure_buffer(size, "ray tracing structure memory", true) else {
        EVENTS[EV_BLOCKS_TITLE].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                size,
                "host ray tracing: no buffer for a block of the title's structure memory; the title's function makes it \
                 in title memory, and no structure is built in it"
            );
        });
        let at = title(size);
        if at != 0 {
            lock_guest_allocations().title.insert(at);
        }
        return at;
    };
    crate::host::name(&resource, || format!("host ray tracing: structure memory, {size} bytes"));
    let (gpu, width) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc().Width) };
    lock_guest_allocations().by_gpu.insert(gpu, GuestAllocation { resource, sparse, len: size, width, arena: false });
    EVENTS[EV_BLOCKS_MADE].fetch_add(1, Ordering::Relaxed);
    tracing::trace!(at = format_args!("{gpu:#x}"), size, "host ray tracing: a block of the title's structure memory made");
    gpu
}

pub(crate) fn free_guest_allocation(at: u64) -> bool {
    if at == 0 || peek_rt_state().is_none() {
        return true;
    }
    if crate::raytracing::bvh::arena_owns(at) && crate::raytracing::bvh::query_arena_range(at) != 0 {
        drop_record_at(at);
        forget_instance_arrays(at, 1);
        return true;
    }
    let (block, title) = {
        let mut b = lock_guest_allocations();
        match b.by_gpu.remove(&at) {
            Some(block) => (Some(block), false),
            None => (None, b.title.remove(&at)),
        }
    };
    if let Some(block) = block {
        let ended_here: Vec<(u64, StructureRecord)> = {
            let mut m = lock_records();
            m.as_mut().map_or_else(Vec::new, |m| {
                let names: Vec<u64> = m.range(at..at + block.len).map(|(&a, _)| a).collect();
                names.into_iter().filter_map(|a| remove_record(m, a).map(|s| (a, s))).collect()
            })
        };
        for (name, s) in ended_here {
            forget_structure(name, Some(s));
        }
        forget_instance_arrays(at, block.len);
        EVENTS[EV_BLOCKS_RELEASED].fetch_add(1, Ordering::Relaxed);
        crate::host::retire((block.resource, block.sparse));
        return false;
    }
    if !title {
        EVENTS[EV_FREED_NEITHER].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: the title frees structure memory at an address that is neither a range its arena \
                 handed out nor a block; the title's function frees it (the first 8 are said)"
            );
        }
        drop_record_at(at);
        forget_instance_arrays(at, 1);
    }
    true
}

#[allow(clippy::type_complexity)]
fn find_guest_range(dest: u64) -> Option<(ID3D12Resource, u64, Option<(Arc<Sparse>, u64)>)> {
    let in_arena = crate::raytracing::bvh::arena_owns(dest);
    let handed = if in_arena { crate::raytracing::bvh::query_arena_range(dest) } else { 0 };
    let mut b = lock_guest_allocations();
    let (&base, block) = b.by_gpu.range_mut(..=dest).next_back()?;
    if dest >= base + block.len {
        return None;
    }
    let range = if in_arena {
        block.arena = true;
        handed
    } else if dest == base {
        block.len
    } else {
        0
    };
    Some((block.resource.clone(), range, block.sparse.clone().map(|s| (s, dest - base))))
}

fn place_in_allocation(dest: u64, need: u64, top: bool, in_slab: bool, what: &'static str) -> Option<Placement> {
    let refuse = |why: Option<usize>| {
        if let Some(why) = why {
            EVENTS[why].fetch_add(1, Ordering::Relaxed);
        }
        lock_records().as_mut().and_then(|m| remove_record(m, dest));
        None
    };
    let found = find_guest_range(dest);
    let range = match &found {
        None | Some((_, 0, _)) => return refuse(Some(EV_UNPLACED)),
        Some((_, range, _)) => *range,
    };
    if in_slab {
        return Some(Placement::Slab);
    }
    match (slab_backing::rule(top, range, need, slab_backing::on()), found) {
        (slab_backing::Rule::Slab, _) => {
            slab_backing::PLACED.fetch_add(1, Ordering::Relaxed);
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::info!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a bottom level's host size is larger than the range the title gave it; built in \
                     a slab range under its name (the first 8 are said)"
                );
            }
            Some(Placement::Slab)
        }
        (slab_backing::Rule::Larger, _) => {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a structure's host size is larger than the range the title gave it; refused \
                     (the first 8 are said)"
                );
            }
            refuse(Some(EV_LARGER))
        }
        (slab_backing::Rule::Range, Some((block, range, None))) => {
            Some(Placement::Block(block, range, None))
        }
        (slab_backing::Rule::Range, Some((block, _, Some((sparse, at))))) => {
            match sparse.span(at, need) {
                Some(span) => Some(Placement::Block(block, need, Some(Arc::new(span)))),
                None => refuse(None),
            }
        }
        (slab_backing::Rule::Range, None) => refuse(Some(EV_UNPLACED)),
    }
}

enum Placement {
    Block(ID3D12Resource, u64, Option<Arc<Span>>),
    Slab,
}

pub(crate) fn window_opened(base: u64, len: u64) {
    let meets = |gpu: u64, width: u64| gpu < base + len && base < gpu + width;
    let blocks = lock_guest_allocations().by_gpu.iter().filter(|(g, b)| meets(**g, b.width)).count();
    let slabs = lock_slabs().by_id.values().filter(|b| meets(b.gpu, b.len)).count();
    let n = (blocks + slabs) as u64;
    if n > 0 {
        OVERLAPS_AT_OPEN.fetch_add(n, Ordering::Relaxed);
        tracing::warn!(
            n,
            "host ray tracing: structure buffers made before streamed memory's range was reserved meet it"
        );
    }
}

#[cfg(feature = "diagnostics")]
fn tally_allocations() -> (u64, u64, u64, u64) {
    let b = lock_guest_allocations();
    let (arena, other): (Vec<&GuestAllocation>, Vec<&GuestAllocation>) = b.by_gpu.values().partition(|b| b.arena);
    let bytes = |v: &[&GuestAllocation]| v.iter().map(|b| b.width).sum::<u64>();
    (arena.len() as u64, bytes(&arena), other.len() as u64, bytes(&other))
}

#[derive(Clone)]
struct SlotTarget {
    resource: ID3D12Resource,
    gpu: u64,
    span: Option<Arc<Span>>,
    holds: Option<Arc<BlasKeepAlive>>,
}

#[derive(Default)]
struct HeapSlotTable {
    by_handle: HashMap<u64, (u64, Option<SlotTarget>)>,
    built: HashMap<u64, SlotTarget>,
}

unsafe impl Send for HeapSlotTable {}

static HEAP_SLOT_TABLE: Mutex<Option<HeapSlotTable>> = Mutex::new(None);

fn lock_heap_slots() -> std::sync::MutexGuard<'static, Option<HeapSlotTable>> {
    HEAP_SLOT_TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

const HT_RETIRED: usize = 0;
const HT_RUN: usize = 1;
const HT_UNREADY: usize = 2;
const HT_DISPATCHES: usize = 3;
const HT_NONE_SHOWN: usize = 4;
static HEAP_TALLY: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(crate) fn show(handle: u64, title: u64, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> Option<ID3D12Resource> {
    let mut s = lock_heap_slots_mut();
    let s = s.get_or_insert_with(HeapSlotTable::default);
    let shown = s.built.get(&title).cloned().or_else(|| {
        peek_rt_state().map(|r| SlotTarget {
            resource: r.empty.clone(),
            gpu: unsafe { r.empty.GetGPUVirtualAddress() },
            span: None,
            holds: None,
        })
    });
    let Some(shown) = shown else {
        HEAP_TALLY[HT_UNREADY].fetch_add(1, Ordering::Relaxed);
        s.by_handle.insert(handle, (title, None));
        return None;
    };
    let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV { Location: shown.gpu },
        },
    };
    let host = host()?;
    unsafe { host.device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at) };
    crate::diag::view_targets::record_descriptor_write(at, None, "as a structure's view");
    let resource = shown.resource.clone();
    if let Some((_, Some(old))) = s.by_handle.insert(handle, (title, Some(shown))) {
        crate::host::retire(old);
    }
    Some(resource)
}

fn note_tlas_built(
    l: &HostList,
    dest: u64,
    resource: &ID3D12Resource,
    gpu: u64,
    span: &Option<Arc<Span>>,
    holds: &Option<Arc<BlasKeepAlive>>,
) {
    {
        let mut s = lock_heap_slots_mut();
        if let Some(s) = s.as_mut()
            && s.built.get(&dest).is_some_and(|b| b.gpu == gpu)
        {
            let shown = s.built.get_mut(&dest).into_iter().chain(
                s.by_handle.values_mut().filter(|(t, _)| *t == dest).filter_map(|(_, now)| now.as_mut()),
            );
            for now in shown.filter(|n| n.gpu == gpu) {
                if let Some(old) = std::mem::replace(&mut now.holds, holds.clone()) {
                    crate::host::retire(old);
                }
                if let Some(old) = std::mem::replace(&mut now.span, span.clone()) {
                    crate::host::retire(old);
                }
            }
            return;
        }
    }
    let shown = SlotTarget { resource: resource.clone(), gpu, span: span.clone(), holds: holds.clone() };
    l.defer_host(move || {
        HEAP_TALLY[HT_RETIRED].fetch_add(1, Ordering::Relaxed);
        crate::host::retire(SlotRepoint { dest, shown: Some(shown.clone()) });
    });
}

struct SlotRepoint {
    dest: u64,
    shown: Option<SlotTarget>,
}

impl Drop for SlotRepoint {
    fn drop(&mut self) {
        let Some(shown) = self.shown.take() else { return };
        HEAP_TALLY[HT_RUN].fetch_add(1, Ordering::Relaxed);
        let handles: Vec<u64> = {
            let mut s = lock_heap_slots_mut();
            let s = s.get_or_insert_with(HeapSlotTable::default);
            let gpu = shown.gpu;
            if let Some(old) = s.built.insert(self.dest, shown) {
                crate::host::retire(old);
            }
            s.by_handle
                .iter()
                .filter(|(_, (title, now))| *title == self.dest && now.as_ref().is_none_or(|n| n.gpu != gpu))
                .map(|(&h, _)| h)
                .collect()
        };
        let (now, stale): (Vec<u64>, Vec<u64>) =
            handles.into_iter().partition(|&h| crate::submission::descriptor::structure_view_at(h) == Some(self.dest));
        if !stale.is_empty() && heap_pass::one_pass() {
            heap_pass::drop_stale(stale.iter().map(|&h| (h, self.dest)));
        } else if !stale.is_empty() {
            let mut s = lock_heap_slots_mut();
            if let Some(s) = s.as_mut() {
                for h in &stale {
                    if let Some((_, Some(old))) = s.by_handle.remove(h) {
                        crate::host::retire(old);
                    }
                }
            }
        }
        for handle in now {
            crate::submission::descriptor::remake(handle, crate::submission::descriptor::host::By::Write);
        }
    }
}

pub(crate) fn heap_structures(list: &HostList, hash: &str) -> bool {
    if peek_rt_state().is_none() {
        tally_program(hash, PG_DROPPED);
        return false;
    }
    HEAP_TALLY[HT_DISPATCHES].fetch_add(1, Ordering::Relaxed);
    let shown = if heap_pass::one_pass() {
        heap_pass::keep_slots(list)
    } else {
        keep_slots_in_three_passes(list)
    };
    if shown == 0 {
        HEAP_TALLY[HT_NONE_SHOWN].fetch_add(1, Ordering::Relaxed);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                hash,
                "host ray tracing: a program that picks structures from the view heap is dispatched while no heap slot \
                 shows a structure: a slot its records name holds no structure view of the layer's"
            );
        });
    }
    true
}

fn keep_slots_in_three_passes(list: &HostList) -> usize {
    let entries: Vec<(u64, u64)> = lock_heap_slots()
        .as_ref()
        .map(|s| s.by_handle.iter().map(|(&h, &(t, _))| (h, t)).collect())
        .unwrap_or_default();
    let stale: Vec<u64> = entries
        .iter()
        .filter(|&&(h, t)| crate::submission::descriptor::structure_view_at(h) != Some(t))
        .map(|&(h, _)| h)
        .collect();
    let unmade: Vec<u64> = {
        let mut s = lock_heap_slots();
        let s = s.get_or_insert_with(HeapSlotTable::default);
        for h in &stale {
            if let Some((_, Some(old))) = s.by_handle.remove(h) {
                crate::host::retire(old);
            }
        }
        s.by_handle.iter().filter(|(_, (_, now))| now.is_none()).map(|(&h, _)| h).collect()
    };
    for handle in unmade {
        crate::submission::descriptor::remake(handle, crate::submission::descriptor::host::By::Write);
    }
    let mut titles: Vec<u64> = Vec::new();
    let mut shown = 0usize;
    if let Some(s) = lock_heap_slots().as_ref() {
        for (title, now) in s.by_handle.values() {
            if let Some(now) = now {
                shown += 1;
                list.keep(&now.resource);
                attach_span(list, &now.span);
                if let Some(holds) = &now.holds {
                    attach_keep_alive(list, holds);
                }
            }
            if !titles.contains(title) {
                titles.push(*title);
            }
        }
    }
    if let Some(m) = lock_records().as_ref() {
        let pool = peek_rt_state().map_or(0, |r| r.copies.gpu);
        for title in &titles {
            if let Some(s) = m.get(title).filter(|s| s.top) {
                note_trace(list, s, pool);
                list.keep(&s.resource);
                attach_span(list, &s.span);
                if let Some(holds) = &s.holds {
                    attach_keep_alive(list, holds);
                }
            }
        }
    }
    shown
}

#[cfg(feature = "diagnostics")]
fn tally_heap_slots() -> [u64; 7] {
    let (mut host, mut empty) = (0u64, 0u64);
    let empty_gpu = peek_rt_state().map(|r| {
        unsafe { r.empty.GetGPUVirtualAddress() }
    });
    if let Some(s) = lock_heap_slots().as_ref() {
        for (_, now) in s.by_handle.values() {
            match now {
                Some(n) if Some(n.gpu) == empty_gpu => empty += 1,
                Some(_) => host += 1,
                None => {}
            }
        }
    }
    let h = |i: usize| HEAP_TALLY[i].load(Ordering::Relaxed);
    [host, empty, h(HT_RETIRED), h(HT_RUN), h(HT_UNREADY), h(HT_DISPATCHES), h(HT_NONE_SHOWN)]
}

pub(crate) fn pool() -> Option<u64> {
    Some(peek_rt_state()?.copies.gpu)
}

pub(crate) fn counters() -> Option<u64> {
    peek_rt_state().map(|r| unsafe { r.counts.GetGPUVirtualAddress() })
}

pub(crate) fn walks_bound(hash: &str) {
    tally_program(hash, PG_WALKS_BOUND);
    if !queries() {
        return;
    }
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(hash, "host ray tracing: a program with query sites runs with its walks (its translation says why)");
    }
}

pub(crate) fn walks_unbuilt(hash: &str, heap: bool) -> bool {
    let dropped = unbuilt::walk_dropped(heap, queries(), unbuilt::on());
    if dropped {
        unbuilt::dropped(hash, 0, "the console's structures, which nothing builds");
    } else if queries() {
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.iter().any(|h| h == hash) {
            said.push(hash.to_owned());
            tracing::warn!(
                hash,
                "host ray tracing: a program runs with its walks of the console's structures, which nothing builds"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let mut u = STRAY_WALK_TALLY.lock().unwrap_or_else(|e| e.into_inner());
        match u.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1 += 1,
            None => u.push((hash.to_owned(), 1)),
        }
    }
    dropped
}

#[cfg(feature = "diagnostics")]
static STRAY_WALK_TALLY: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

fn read_guest<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_into(at as *const u8, bytes).then_some(v)
}

struct BuildPlan {
    dest: u64,
    top: bool,
    flags: u32,
    count: u32,
    layout: u64,
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    decodes: Vec<(usize, (u64, u64), u32, bool, u32)>,
    positions: Vec<(usize, (u64, u64), u32, u32)>,
    vertex_checks: Vec<(usize, (u64, u64), u32, u32, u32)>,
    index_checks: Vec<(usize, (u64, u64), u32, u32)>,
    transforms: Vec<(usize, u64, [u32; 12])>,
    instances: Option<(u64, u32)>,
    array: Option<Arc<Range>>,
    info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    block: Option<(ID3D12Resource, u64)>,
    span: Option<Arc<Span>>,
    scratch: Option<(Scratch, u64)>,
    posts: Vec<u64>,
    #[cfg(feature = "diagnostics")]
    described: Vec<[u32; 16]>,
    #[cfg(feature = "diagnostics")]
    sources: Vec<TriangleSource>,
}

pub(crate) fn build_structures(list: usize, count: u32, descs: *const u8) {
    let Some(ready) = ensure_rt_state() else { return };
    EVENTS[EV_CALL_BUILDS].fetch_add(1, Ordering::Relaxed);
    let count = u64::from(count.min(4096));
    let scratches: Vec<u64> = (0..count).map(|i| read_guest::<u64>(descs as u64 + i * 80 + 0x28).unwrap_or(0)).collect();
    let mut jobs = Vec::new();
    for i in 0..count {
        let d = descs as u64 + i * 80;
        let Some(dest) = read_guest::<u64>(d).filter(|&a| a != 0) else { continue };
        let posts = read_size_requests(d);
        if let Some(mut job) = plan_build(dest, d + 8) {
            job.posts = posts;
            size_build_plan(ready, &mut job);
            let standing = (job.flags & update_inputs::PERFORM_UPDATE != 0)
                .then(|| {
                    let m = lock_records();
                    let s = m.as_ref().and_then(|m| m.get(&dest));
                    update_of(s, &job).ok().and(s).map(|s| {
                        (
                            s.size,
                            s.lease.is_some() && update_inputs::Check::current().checks_source(),
                        )
                    })
                })
                .flatten();
            let (need, what, in_slab) = match standing {
                Some((size, in_slab)) => (size, "an update", in_slab),
                None if job.flags & update_inputs::PERFORM_UPDATE != 0 => {
                    (job.info.ResultDataMaxSizeInBytes, "an update with no structure of its inputs, a full build", false)
                }
                None => (job.info.ResultDataMaxSizeInBytes, "a build", false),
            };
            let Some(placement) = place_in_allocation(dest, need, job.top, in_slab, what) else {
                continue;
            };
            let Some(scratch) = slice_guest_scratch(&job, scratches[i as usize], &scratches) else {
                continue;
            };
            if let Placement::Block(block, bytes, span) = placement {
                job.block = Some((block, bytes));
                job.span = span;
            }
            job.scratch = Some(scratch);
            jobs.push(job);
        }
    }
    record_call(list, jobs, false);
}

fn update_of(standing: Option<&StructureRecord>, job: &BuildPlan) -> Result<u32, update_inputs::NoUpdate> {
    update_inputs::update_flags(
        standing.map(|s| (s.top, s.updatable, s.inputs)),
        job.top,
        job.flags,
        job.layout,
        update_inputs::Check::current(),
    )
}

fn slice_guest_scratch(job: &BuildPlan, at: u64, all: &[u64]) -> Option<(Scratch, u64)> {
    let refuse = |why: usize| {
        EVENTS[why].fetch_add(1, Ordering::Relaxed);
        lock_records()
            .as_mut()
            .and_then(|m| remove_record(m, job.dest));
        None
    };
    if at == 0 {
        return refuse(EV_SCRATCH_NONE);
    }
    let Some(copy) = crate::memory::shadow::find(at, 1).filter(|c| c.owned()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: a build's scratch is not in memory the card owns; refused"
            );
        });
        return refuse(EV_SCRATCH_NOT_OWNED);
    };
    let requested = if job.flags & update_inputs::PERFORM_UPDATE != 0 {
        job.info.UpdateScratchDataSizeInBytes
    } else {
        job.info.ScratchDataSizeInBytes
    };
    let range =
        build_overlap::guest_bytes(at, copy.left(at), all, requested, build_overlap::enabled());
    let gpu = copy.gpu(at);
    if !gpu.is_multiple_of(256) {
        return refuse(EV_SCRATCH_UNALIGNED);
    }
    PENDING_MIRRORS.with(|c| c.borrow_mut().push((copy, at, range)));
    Some((Scratch::Guest { at, gpu }, range))
}

fn read_size_requests(d: u64) -> Vec<u64> {
    let (Some(n), Some(at)) = (read_guest::<u32>(d + 0x30), read_guest::<u64>(d + 0x38)) else { return Vec::new() };
    let mut asks = Vec::new();
    for p in 0..u64::from(n.min(16)) {
        let (Some(dest), Some(kind)) = (read_guest::<u64>(at + p * 16), read_guest::<u32>(at + p * 16 + 8)) else { continue };
        if dest == 0 {
            continue;
        }
        if kind == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE.0 as u32 {
            EVENTS[EV_POST_ASKED].fetch_add(1, Ordering::Relaxed);
            asks.push(dest);
            continue;
        }
        EVENTS[EV_POST_OTHER_TYPE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&kind) {
            said.push(kind);
            tracing::warn!(
                kind,
                dest = format_args!("{dest:#x}"),
                "host ray tracing: the title asks for post-build information of a type other \
                 than the compacted size; not answered"
            );
        }
    }
    asks
}

pub(crate) fn rehydrate_structures(list: usize, count: u32, descs: *const u8, cpu: *const u64) {
    let Some(ready) = ensure_rt_state() else { return };
    EVENTS[EV_CALL_REHYDRATES].fetch_add(1, Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = cpu;
    let mut jobs = Vec::new();
    let dests: Vec<(u64, u64, u64)> = (0..u64::from(count.min(4096)))
        .filter_map(|i| {
            let d = descs as u64 + i * 48;
            read_guest::<u64>(d).filter(|&a| a != 0).map(|dest| (i, d, dest))
        })
        .collect();
    let over = lock_records().as_ref().map_or(0, |m| dests.iter().filter(|e| m.contains_key(&e.2)).count());
    EVENTS[EV_REHYDRATE_OVER].fetch_add(over as u64, Ordering::Relaxed);
    for (i, d, dest) in dests {
        #[cfg(not(feature = "diagnostics"))]
        let _ = i;
        if let Some(mut job) = plan_build(dest, d + 8) {
            job.flags &= !0x20;
            size_build_plan(ready, &mut job);
            #[cfg(feature = "diagnostics")]
            check_leaf_opacity(&job, d, cpu as u64, i);
            jobs.push(job);
        }
    }
    record_call(list, jobs, true);
}

pub(crate) fn copy_structure(list: usize, dest: u64, source: u64, mode: u32) {
    let Some(ready) = ensure_rt_state() else { return };
    const COMPACT: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT.0 as u32;
    EVENTS[EV_CALL_COPIES].fetch_add(1, Ordering::Relaxed);
    if mode != COMPACT && mode != D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32 {
        EVENTS[EV_COPY_OTHER_MODE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&mode) {
            said.push(mode);
            tracing::warn!(
                mode,
                "host ray tracing: a structure copy of a mode other than clone and compact; made as a clone"
            );
        }
    }
    let sized = lock_records().as_ref().and_then(|m| m.get(&source)).map(|from| {
        let compact = (mode == COMPACT)
            .then(|| {
                if !from.compactable {
                    EVENTS[EV_COMPACT_UNFLAGGED].fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                let n = from.compacted_size();
                if n.is_none() {
                    EVENTS[EV_COMPACT_UNREAD].fetch_add(1, Ordering::Relaxed);
                }
                n
            })
            .flatten();
        let size = compact.unwrap_or(from.size);
        (compact, size, update_inputs::CopySource { gpu: from.gpu, top: from.top, bytes: size })
    });
    let Some((compact, size, planned)) = sized else {
        EVENTS[EV_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
        lock_records().as_mut().and_then(|m| remove_record(m, dest));
        return;
    };
    let what = if compact.is_some() { "a compaction copy" } else { "a copy" };
    let Some(placement) = place_in_allocation(dest, size, planned.top, false, what) else {
        return;
    };
    let (block, span, lease) = match placement {
        Placement::Block(block, _, span) => (block, span, None),
        Placement::Slab => match SlabRange::take(size) {
            Some(lease) => (lease.resource.clone(), None, Some(Arc::new(lease))),
            None => {
                lock_records().as_mut().and_then(|m| remove_record(m, dest));
                return;
            }
        },
    };
    let done = crate::submission::list::with_recording(list as crate::device::object::This, |l, state| {
        let _native = l.list.native_section();
        let mut m = lock_records();
        let m = m.get_or_insert_with(BTreeMap::new);
        let Some(from) = m.get(&source) else {
            EVENTS[EV_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
            remove_record(m, dest);
            return;
        };
        let bytes = match compact {
            Some(_) if from.compactable => from.compacted_size(),
            Some(_) => None,
            None => Some(from.size),
        };
        let now = bytes.map(|bytes| update_inputs::CopySource { gpu: from.gpu, top: from.top, bytes });
        if !update_inputs::copy_planned_for(planned, now, update_inputs::checked()) {
            update_inputs::MOVED.fetch_add(1, Ordering::Relaxed);
            remove_record(m, dest);
            return;
        }
        let (from_gpu, from_size, top, inputs) = (from.gpu, from.size, from.top, from.inputs);
        let (holds, under) = (from.holds.clone(), from.under.clone());
        let (updatable, compactable, compacted, updated) = match compact {
            Some(_) => (from.updatable, false, None, None),
            None => (from.updatable, from.compactable, from.compacted.clone(), from.updated.clone()),
        };
        if let Some(n) = compact {
            EVENTS[EV_COMPACTED].fetch_add(1, Ordering::Relaxed);
            EVENTS[EV_COMPACTED_FROM].fetch_add(from.size, Ordering::Relaxed);
            EVENTS[EV_COMPACTED_TO].fetch_add(n, Ordering::Relaxed);
        }
        let (from_resource, from_span) = (from.resource.clone(), from.span.clone());
        let (from_range, ranges) = (from.range.clone(), from.ranges.clone());
        let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
            remove_record(m, dest);
            return;
        };
        let (resource, gpu) = (block, lease.as_ref().map_or(dest, |l| l.gpu));
        if let Some(lease) = &lease {
            l.hold(Box::new(lease.clone()));
        }
        let fits = |s: &StructureRecord| s.range.as_ref().zip(from_range.as_ref()).is_some_and(|(d, f)| d.len >= f.len);
        let range = from_range.as_ref().and_then(|f| {
            let own = m.get(&dest).filter(|s| s.top == top && fits(s)).and_then(|s| s.range.clone());
            own.or_else(|| claim_pool_range(f.len, f.triangles, f.array))
        });
        if top && from_range.is_some() && range.is_none() {
            remove_record(m, dest);
            return;
        }
        let how = if compact.is_some() {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE
        };
        l.structure_read(from_gpu, from_size);
        l.structure_write(gpu, size);
        unsafe {
            l4.ResourceBarrier(&[uav_barrier()]);
            l4.CopyRaytracingAccelerationStructure(gpu, from_gpu, how);
        }
        if let (Some(f), Some(r)) = (&from_range, &range) {
            let copies = &ready.copies;
            copies.copy.bind(l);
            let quads = (f.len / 16) as u32;
            let groups = quads.div_ceil(64).clamp(1, DISPATCH_GROUP_LIMIT);
            unsafe {
                let constants = [f.at as u32, r.at as u32, quads, groups * 64];
                l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
                l.list.Dispatch(groups, 1, 1);
            }
            l.hold(Box::new([f.clone(), r.clone()]));
            l.structure_read(copies.gpu + f.at, f.len);
            l.structure_write(copies.gpu + r.at, r.len);
            state.host_compute_lost();
            POOL_TALLY[PT_COPIED].fetch_add(1, Ordering::Relaxed);
        }
        unsafe { l4.ResourceBarrier(&[uav_barrier()]) };
        l.keep(&from_resource);
        l.keep(&resource);
        attach_span(l, &from_span);
        attach_span(l, &span);
        insert_record(
            m,
            dest,
            StructureRecord {
                resource,
                gpu,
                size,
                lease,
                span,
                top,
                updatable,
                inputs,
                holds,
                range,
                ranges,
                under,
                compactable,
                compacted,
                updated,
            },
        );
        EVENTS[EV_COPIES].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        if top {
            with_diag_map(&RECENT_TLAS_INSTANCES, |m| {
                if let Some(d) = m.get(&source).cloned() {
                    m.insert(dest, d);
                }
            });
        } else {
            with_diag_map(&BUILD_ORIGINS, |m| {
                let geometries = m.get(&source).map(|f| f.geometries.clone()).unwrap_or_default();
                m.insert(dest, BuildOrigin { how: format!("copied from {source:#x}"), geometries });
            });
        }
    });
    if done.is_none() {
        EVENTS[EV_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

fn plan_build(dest: u64, inputs: u64) -> Option<BuildPlan> {
    let mut job = plan_inputs(dest, inputs)?;
    job.layout = update_inputs::layout(job.top, job.count, &job.geometries, |g| job.transforms.iter().any(|t| t.0 == g));
    Some(job)
}

fn plan_inputs(dest: u64, inputs: u64) -> Option<BuildPlan> {
    let refuse = |r: SkipReason| -> Option<BuildPlan> {
        r.count();
        lock_records().as_mut().and_then(|m| remove_record(m, dest));
        None
    };
    let BuildInputs { top, flags, count, descs: at } = match read_build_inputs(inputs) {
        Ok(h) => h,
        Err(r) => return refuse(r),
    };
    let mut job = BuildPlan {
        dest,
        top,
        flags,
        count,
        layout: 0,
        geometries: Vec::new(),
        decodes: Vec::new(),
        positions: Vec::new(),
        vertex_checks: Vec::new(),
        index_checks: Vec::new(),
        transforms: Vec::new(),
        instances: None,
        array: None,
        info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default(),
        block: None,
        span: None,
        scratch: None,
        posts: Vec::new(),
        #[cfg(feature = "diagnostics")]
        described: Vec::new(),
        #[cfg(feature = "diagnostics")]
        sources: Vec::new(),
    };
    if count == 0 {
        return Some(job);
    }
    if top {
        let len = u64::from(count) * 64;
        let Some(copy) = crate::memory::shadow::find(at, len).filter(|c| c.left(at) >= len) else {
            return refuse(SkipReason::NoCopy);
        };
        let gpu = copy.gpu(at);
        if gpu % 4 != 0 {
            return refuse(SkipReason::Alignment);
        }
        job.instances = Some((gpu, (gpu & 15) as u32));
        #[cfg(feature = "diagnostics")]
        {
            let mut d = vec![[0u32; 16]; count.min(1 << 16) as usize];
            let bytes = unsafe { std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), d.len() * 64) };
            if crate::host::read_title(at as *const u8, bytes) {
                job.described = d;
            }
        }
        PENDING_MIRRORS.with(|c| c.borrow_mut().push((copy, at, len)));
        return Some(job);
    }
    let mut copies = Vec::new();
    for i in 0..u64::from(count.min(BLAS_GEOMETRY_CAP)) {
        match translate_for_build(at + i * 56, &mut copies) {
            Ok((g, decode, positions, transform, checks, seen)) => {
                if let Some((source, triangles, swap, len)) = decode {
                    job.decodes.push((job.geometries.len(), source, triangles, swap, len));
                }
                let t = unsafe { g.Anonymous.Triangles };
                if let Some((source, stride)) = checks.vertices {
                    job.vertex_checks.push((job.geometries.len(), source, t.VertexCount, stride, t.VertexFormat.0 as u32));
                }
                if let Some((source, size)) = checks.indices {
                    job.index_checks.push((job.geometries.len(), source, t.IndexCount, size));
                }
                if let Some((source, stride)) = positions {
                    let vertices = unsafe { g.Anonymous.Triangles.VertexCount };
                    job.positions.push((job.geometries.len(), source, vertices, stride));
                }
                if let Some((at, bytes)) = transform {
                    job.transforms.push((job.geometries.len(), at, bytes));
                }
                job.geometries.push(g);
                #[cfg(feature = "diagnostics")]
                job.sources.push(seen);
                #[cfg(not(feature = "diagnostics"))]
                let () = seen;
            }
            Err(r) => return refuse(r),
        }
    }
    PENDING_MIRRORS.with(|c| c.borrow_mut().extend(copies));
    Some(job)
}

fn size_build_plan(ready: &RtState, job: &mut BuildPlan) {
    let stand_in = unsafe { ready.empty.GetGPUVirtualAddress() };
    let mut geometries = job.geometries.clone();
    for g in job.transforms.iter().map(|t| t.0) {
        geometries[g].Anonymous.Triangles.Transform3x4 = stand_in;
    }
    for g in job.decodes.iter().map(|d| d.0) {
        geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
    }
    for g in job.positions.iter().map(|p| p.0).chain(job.vertex_checks.iter().map(|c| c.0)) {
        geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = stand_in;
    }
    for g in job.index_checks.iter().map(|c| c.0) {
        geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
    }
    let instances = if job.top && job.count > 0 { stand_in } else { 0 };
    let inputs = assemble_host_inputs(job.top, job.flags & !0x20, job.count, &geometries, instances);
    unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut job.info) };
}

thread_local! {
    static PENDING_MIRRORS: std::cell::RefCell<Vec<(Arc<crate::memory::shadow::Shadow>, u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn size_component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

fn size_vertex(format: u32) -> u64 {
    match format {
        6 => 12,
        16 | 10 | 13 | 11 => 8,
        34 | 37 | 35 | 24 | 28 | 31 => 4,
        _ => 2,
    }
}

#[cfg(feature = "diagnostics")]
type SourceNote = TriangleSource;
#[cfg(not(feature = "diagnostics"))]
type SourceNote = ();

const BLAS_GEOMETRY_CAP: u32 = 1 << 16;

struct BuildInputs {
    top: bool,
    flags: u32,
    count: u32,
    descs: u64,
}

fn read_build_inputs(at: u64) -> Result<BuildInputs, SkipReason> {
    let (Some(kind), Some(flags), Some(count), Some(layout), Some(descs)) =
        (read_guest::<u32>(at), read_guest::<u32>(at + 4), read_guest::<u32>(at + 8), read_guest::<u32>(at + 12), read_guest::<u64>(at + 16))
    else {
        return Err(SkipReason::Unreadable);
    };
    if count > 0 && layout != 0 {
        return Err(SkipReason::Layout);
    }
    Ok(BuildInputs { top: kind == 0, flags: flags & 0x3F, count, descs })
}

struct TranslatedGeometry {
    desc: D3D12_RAYTRACING_GEOMETRY_DESC,
    index_format: u32,
    vertex_format: u32,
    transform: u64,
    indices: u32,
    vertices: u32,
    ib: u64,
    vb: u64,
    stride: u64,
    swap: bool,
}

fn translate_geometry(g: u64, stand_in: u64) -> Result<TranslatedGeometry, SkipReason> {
    let r = |at: u64| read_guest::<u32>(at).ok_or(SkipReason::Unreadable);
    let r64 = |at: u64| read_guest::<u64>(at).ok_or(SkipReason::Unreadable);
    if r(g)? != 0 {
        return Err(SkipReason::Procedural);
    }
    let flags = r(g + 4)?;
    let transform = r64(g + 8)?;
    let (index_format, vertex_format) = (r(g + 16)?, r(g + 20)?);
    let (indices, vertices) = (r(g + 24)?, r(g + 28)?);
    let (ib, vb) = (r64(g + 32)?, r64(g + 40)?);
    let stride_word = r64(g + 48)?;
    let stride = stride_word & 0x7FFF;
    let swap = stride_word & 0x8000 != 0;
    let comp = size_component(vertex_format).ok_or(SkipReason::VertexFormat)?;
    if vertices > 0 && stride % comp != 0 {
        return Err(SkipReason::Alignment);
    }
    let (vertex_host, stride_host) = if vertex_format == 16 {
        (DXGI_FORMAT_R32G32B32_FLOAT, 12)
    } else {
        let tight = safe_inputs::tight_stride(vertex_format).filter(|_| safe_inputs::on());
        (DXGI_FORMAT(vertex_format as i32), tight.unwrap_or(stride))
    };
    let (index_host, count_host) = match index_format {
        0 => (DXGI_FORMAT_UNKNOWN, indices),
        57 | 42 => (DXGI_FORMAT(index_format as i32), indices),
        53 => (DXGI_FORMAT_R16_UINT, indices / 3 * 3),
        _ => return Err(SkipReason::IndexFormat),
    };
    if safe_inputs::on() && index_format != 0 && count_host > 0 && vertices == 0 {
        return Err(SkipReason::Counts);
    }
    let present = |yes: bool| if yes { stand_in } else { 0 };
    let desc = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(flags as i32 & 3),
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: present(transform != 0),
                IndexFormat: index_host,
                VertexFormat: vertex_host,
                IndexCount: count_host,
                VertexCount: vertices,
                IndexBuffer: present(index_format != 0),
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                    StartAddress: present(vertices > 0),
                    StrideInBytes: stride_host,
                },
            },
        },
    };
    Ok(TranslatedGeometry { desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap })
}

fn assemble_host_inputs(
    top: bool,
    flags: u32,
    count: u32,
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
    instances: u64,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    let preferred = trace_preference::host_flags(top, flags, trace_preference::Preference::get());
    let host = trace_preference::with_memory(top, preferred, trace_preference::minimize());
    trace_preference::note(top, flags, host);
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: if top {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL
        },
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(host as i32),
        NumDescs: if top { count } else { geometries.len() as u32 },
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if top {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() }
        },
    }
}

pub(crate) fn answer_prebuild(inputs: u64, stream: u64) -> Option<[u64; 3]> {
    let Some(ready) = ensure_rt_state() else {
        EVENTS[EV_PREBUILD_CONSOLE].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    if stream != 0 {
        EVENTS[EV_PREBUILD_STREAM].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                stream = format_args!("{stream:#x}"),
                "host ray tracing: a prebuild with a stream description; answered with the host's sizes of its \
                 inputs, the description not read"
            );
        });
    }
    let stand_in = unsafe { ready.empty.GetGPUVirtualAddress() };
    let sized = read_build_inputs(inputs).and_then(|h| {
        let mut geometries = Vec::new();
        if !h.top {
            for i in 0..u64::from(h.count.min(BLAS_GEOMETRY_CAP)) {
                geometries.push(translate_geometry(h.descs + i * 56, stand_in)?.desc);
            }
        }
        let instances = if h.top && h.count > 0 { stand_in } else { 0 };
        let mut inputs = assemble_host_inputs(h.top, h.flags, h.count, &geometries, instances);
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
        if inputs.Flags.0 as u32 != h.flags && trace_preference::sampling() {
            let host = (info.ResultDataMaxSizeInBytes, info.ScratchDataSizeInBytes);
            inputs.Flags = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(h.flags as i32);
            let mut title = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
            unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut title) };
            trace_preference::sample((title.ResultDataMaxSizeInBytes, title.ScratchDataSizeInBytes), host);
        }
        Ok((h.top, h.top.then_some(h.count), info))
    });
    match sized {
        Ok((top, top_count, info)) => {
            EVENTS[if top { EV_PREBUILD_TOP } else { EV_PREBUILD_BOTTOM }].fetch_add(1, Ordering::Relaxed);
            if let Some(count) = top_count.filter(|_| info.ResultDataMaxSizeInBytes > 0) {
                let mut asked = lock_tlas_capacity();
                let most = asked.entry(info.ResultDataMaxSizeInBytes).or_insert(0);
                *most = (*most).max(count);
            }
            let result = info.ResultDataMaxSizeInBytes;
            let scratch = if result > 0 { info.ScratchDataSizeInBytes.max(256) } else { info.ScratchDataSizeInBytes };
            Some([result, scratch, info.UpdateScratchDataSizeInBytes])
        }
        Err(r) => {
            r.zero();
            Some([0; 3])
        }
    }
}

#[allow(clippy::type_complexity)]
fn translate_for_build(
    g: u64,
    copies: &mut Vec<(Arc<crate::memory::shadow::Shadow>, u64, u64)>,
) -> Result<
    (
        D3D12_RAYTRACING_GEOMETRY_DESC,
        Option<((u64, u64), u32, bool, u32)>,
        Option<((u64, u64), u32)>,
        Option<(u64, [u32; 12])>,
        Checks,
        SourceNote,
    ),
    SkipReason,
> {
    let TranslatedGeometry { mut desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap } =
        translate_geometry(g, 0)?;
    let comp = size_component(vertex_format).ok_or(SkipReason::VertexFormat)?;
    let safe = safe_inputs::on();
    let mut checks = Checks::default();
    let mut copy_of = |at: u64, len: u64| -> Result<u64, SkipReason> {
        let c = crate::memory::shadow::find(at, len).ok_or(SkipReason::NoCopy)?;
        if c.left(at) < len {
            return Err(SkipReason::NoCopy);
        }
        let gpu = c.gpu(at);
        copies.push((c, at, len));
        Ok(gpu)
    };
    let transform_bytes = if transform != 0 {
        Some((transform, read_guest::<[u32; 12]>(transform).ok_or(SkipReason::Unreadable)?))
    } else {
        None
    };
    let quantised = vertex_format == 16;
    let mut positions = None;
    let vertex_gpu = if vertices > 0 {
        let len = u64::from(vertices - 1) * stride + size_vertex(vertex_format);
        let gpu = if quantised {
            let header = vb.checked_sub(QUANTISED_HEADER_BYTES).ok_or(SkipReason::Header)?;
            crate::memory::streamed::card_pieces::header(header, vb);
            read_guest::<[u32; 8]>(crate::memory::streamed::card_pieces::readable(header, QUANTISED_HEADER_BYTES, crate::memory::streamed::card_pieces::Reader::Header)).ok_or(SkipReason::Header)?;
            copy_of(header, QUANTISED_HEADER_BYTES + len)? + QUANTISED_HEADER_BYTES
        } else {
            copy_of(vb, len)?
        };
        if gpu % comp != 0 {
            return Err(SkipReason::Alignment);
        }
        if quantised {
            let header = gpu - QUANTISED_HEADER_BYTES;
            positions = Some(((header & !15, header & 15), stride as u32));
            0
        } else if safe && safe_inputs::tight_stride(vertex_format).is_some() {
            checks.vertices = Some(((gpu & !15, gpu & 15), stride as u32));
            0
        } else {
            gpu
        }
    } else {
        0
    };
    let (index_gpu, decode) = match index_format {
        0 => (0, None),
        57 | 42 => {
            let size = if index_format == 57 { 2 } else { 4 };
            let gpu = copy_of(ib, u64::from(indices) * size)?;
            if gpu % size != 0 {
                return Err(SkipReason::Alignment);
            }
            if safe && indices > 0 {
                checks.indices = Some(((gpu & !15, gpu & 15), size as u32));
                (0, None)
            } else {
                (gpu, None)
            }
        }
        _ => {
            let len = crate::raytracing::bvh::measure_packed_indices(ib);
            if len == 0 {
                return Err(SkipReason::Unreadable);
            }
            let gpu = copy_of(ib, len)?;
            if gpu % 4 != 0 {
                return Err(SkipReason::Alignment);
            }
            let len = u32::try_from(len).unwrap_or(u32::MAX);
            (0, Some(((gpu & !15, gpu & 15), indices / 3, swap, len)))
        }
    };
    unsafe {
        let t = &mut desc.Anonymous.Triangles;
        t.Transform3x4 = 0;
        t.IndexBuffer = index_gpu;
        t.VertexBuffer.StartAddress = vertex_gpu;
    }
    #[cfg(feature = "diagnostics")]
    let seen = TriangleSource {
        vertices_at: vb,
        indices_at: ib,
        transform_at: transform,
        stride,
        vertex_format,
        index_format,
        swap,
        vertices,
        indices,
    };
    #[cfg(not(feature = "diagnostics"))]
    let seen = ();
    Ok((desc, decode, positions, transform_bytes, checks, seen))
}

#[derive(Default)]
struct Checks {
    vertices: Option<((u64, u64), u32)>,
    indices: Option<((u64, u64), u32)>,
}

fn stage_transforms(l: &HostList, jobs: &mut Vec<BuildPlan>) {
    let n: usize = jobs.iter().map(|j| j.transforms.len()).sum();
    if n == 0 {
        return;
    }
    let Some((gpu, data)) = l.scratch(48 * n as u64) else {
        EVENTS[EV_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        let mut m = lock_records();
        jobs.retain(|j| {
            if j.transforms.is_empty() {
                return true;
            }
            m.as_mut().and_then(|m| remove_record(m, j.dest));
            false
        });
        return;
    };
    let mut at = 0u64;
    for job in jobs.iter_mut() {
        for &(g, _, bytes) in &job.transforms {
            let bytes = safe_inputs::transform(bytes);
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<u8>(), data.add(at as usize), 48) };
            job.geometries[g].Anonymous.Triangles.Transform3x4 = gpu + at;
            at += 48;
        }
    }
    EVENTS[EV_TRANSFORMS].fetch_add(n as u64, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        let kept: Vec<(u64, [u32; 12])> =
            jobs.iter().flat_map(|j| j.transforms.iter().map(|&(_, at, bytes)| (at, bytes))).collect();
        l.defer_host(move || compare_transforms(&kept));
    }
}

#[cfg(feature = "diagnostics")]
fn compare_transforms(kept: &[(u64, [u32; 12])]) {
    for &(at, bytes) in kept {
        let mut now = [0u32; 12];
        let to = unsafe { std::slice::from_raw_parts_mut(now.as_mut_ptr().cast::<u8>(), 48) };
        let i = if !crate::host::read_title(at as *const u8, to) {
            TR_UNREADABLE
        } else if now != bytes {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{at:#x}"),
                    "host ray tracing: a geometry transform changed in title memory between the title's build call and \
                     the submission of its list, the build used the bytes at the call (the first 8 are said)"
                );
            }
            TR_CHANGED
        } else {
            TR_SAME
        };
        TRANSFORM_TALLY[i].fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(feature = "diagnostics")]
static TRANSFORM_TALLY: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
#[cfg(feature = "diagnostics")]
const TR_SAME: usize = 0;
#[cfg(feature = "diagnostics")]
const TR_CHANGED: usize = 1;
#[cfg(feature = "diagnostics")]
const TR_UNREADABLE: usize = 2;

fn record_call(list: usize, jobs: Vec<BuildPlan>, rehydrate: bool) {
    let copies = PENDING_MIRRORS.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if jobs.is_empty() {
        return;
    }
    let Some(ready) = peek_rt_state() else { return };
    let done = crate::submission::list::with_recording(list as crate::device::object::This, |l, state| {
        let _native = l.list.native_section();
        for (copy, at, len) in &copies {
            copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
        }
        let passes = record_builds(ready, l, jobs, rehydrate);
        if passes {
            state.host_compute_lost();
        }
    });
    if done.is_none() {
        EVENTS[EV_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

type TopTable = (usize, ID3D12Resource, Arc<BlasKeepAlive>, Arc<Vec<Arc<Range>>>, Underlying);

fn rewrite_instances(ready: &RtState, l: &HostList, jobs: &mut [BuildPlan], written: &mut Vec<ID3D12Resource>, passes: &mut bool) -> Vec<TopTable> {
    let mut tables: Vec<TopTable> = Vec::new();
    for (k, job) in jobs.iter_mut().enumerate() {
        if job.top {
            job.array = assign_instance_array(job);
        }
        let Some((source, bias)) = job.instances else { continue };
        let Some(array) = job.array.clone() else {
            continue;
        };
        let Some(out) = create_rt_buffer(u64::from(job.count) * 64, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing instances")
        else {
            continue;
        };
        let live = snapshot_blases(ready.copies.gpu);
        let (table, offsets, holds) = (&live.table, &live.offsets, live.holds.clone());
        let (ranges, under) = (live.ranges.clone(), live.under.clone());
        let bytes = (table.len() as u64 * 8).max(16);
        let Some((table_gpu, data)) = l.scratch(bytes) else { continue };
        unsafe { std::ptr::copy_nonoverlapping(table.as_ptr().cast::<u8>(), data, table.len() * 8) };
        let bytes = (offsets.len() as u64 * 4).max(16);
        let Some((offsets_gpu, data)) = l.scratch(bytes) else { continue };
        unsafe { std::ptr::copy_nonoverlapping(offsets.as_ptr().cast::<u8>(), data, offsets.len() * 4) };
        ready.copies.instances.bind(l);
        l.hold(Box::new(array.clone()));
        #[cfg(feature = "diagnostics")]
        tally_instances(&job.described, table, offsets);
        let array_gpu = ready.copies.gpu + array.at;
        unsafe {
            let constants = [job.count, (table.len() / 2) as u32, bias, u32::from(safe_inputs::on())];
            l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list.SetComputeRootShaderResourceView(1, source - u64::from(bias));
            l.list.SetComputeRootShaderResourceView(2, table_gpu);
            l.list.SetComputeRootShaderResourceView(3, offsets_gpu);
            l.list.SetComputeRootUnorderedAccessView(4, out.GetGPUVirtualAddress());
            l.list.SetComputeRootUnorderedAccessView(
                5,
                ready.counts.GetGPUVirtualAddress() + u64::from(kelvaroq_shader::emit::sites::RT_COUNTS) * 4,
            );
            l.list.SetComputeRootUnorderedAccessView(6, array_gpu);
            l.list.ResourceBarrier(&[uav_barrier()]);
            l.list.Dispatch(job.count.div_ceil(64), 1, 1);
        }
        l.keep(&ready.counts);
        POOL_TALLY[PT_ARRAYS].fetch_add(1, Ordering::Relaxed);
        *passes = true;
        tables.push((k, out.clone(), holds, ranges, under));
        written.push(out);
    }
    if !written.is_empty() {
        let mut barriers = vec![uav_barrier()];
        barriers.extend(written.iter().map(|w| {
            transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)
        }));
        unsafe { l.list.ResourceBarrier(&barriers) };
        for w in written.iter() {
            l.keep(w);
        }
    }
    tables
}

fn blas_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_RT_BLAS_FIRST").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "host ray tracing: a call's bottom levels are placed before its top levels' instances are rewritten, so that a              new bottom level shows in the same picture as on the console (KELVAROQ_RT_BLAS_FIRST=0: the order before)"
        );
        on
    })
}

fn record_order(tops: &[bool], blas_first: bool) -> Vec<usize> {
    if !blas_first {
        return (0..tops.len()).collect();
    }
    let bottoms = (0..tops.len()).filter(|&k| !tops[k]);
    bottoms.chain((0..tops.len()).filter(|&k| tops[k])).collect()
}

fn record_builds(ready: &RtState, l: &HostList, mut jobs: Vec<BuildPlan>, rehydrate: bool) -> bool {
    let _zone = kelvaroq_tracy::zone!("ray tracing: host structure builds recorded");
    crate::raytracing::bvh::note_alloc_failures();
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else { return false };
    stage_transforms(l, &mut jobs);
    if jobs.is_empty() {
        return false;
    }
    let decoded: u64 = jobs
        .iter()
        .flat_map(|j| {
            let indices = j.decodes.iter().map(|d| size_decoded_indices(d.2));
            let checked = j.vertex_checks.iter().map(|c| safe_inputs::vertex_bytes(c.4, c.2));
            let checked = checked.chain(j.index_checks.iter().map(|c| safe_inputs::index_bytes(c.3, c.2)));
            indices.chain(j.positions.iter().map(|p| (u64::from(p.2) * 12).next_multiple_of(256))).chain(checked)
        })
        .sum();
    let mut passes = false;
    let mut written: Vec<ID3D12Resource> = Vec::new();
    if decoded > 0
        && let Some(out) = create_rt_buffer(decoded, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing decoded inputs")
    {
        let base = unsafe { out.GetGPUVirtualAddress() };
        let mut at = 0u64;
        if jobs.iter().any(|j| !j.decodes.is_empty()) {
            ready.decode.bind(l);
        }
        let safe = safe_inputs::on();
        for job in &mut jobs {
            for &(g, (source, bias), triangles, swap, len) in &job.decodes {
                let vertices = if safe { unsafe { job.geometries[g].Anonymous.Triangles.VertexCount } } else { 0 };
                unsafe {
                    let constants = [triangles, u32::from(swap), bias as u32, vertices, if safe { len } else { 0 }, 0, 0, 0];
                    l.list.SetComputeRoot32BitConstants(0, 8, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, base + at);
                    l.list.Dispatch(triangles.div_ceil(2).div_ceil(64).max(1), 1, 1);
                    job.geometries[g].Anonymous.Triangles.IndexBuffer = base + at;
                }
                at += size_decoded_indices(triangles);
                EVENTS[EV_DECODED].fetch_add(1, Ordering::Relaxed);
            }
        }
        if jobs.iter().any(|j| !j.positions.is_empty()) {
            ready.positions.bind(l);
        }
        for job in &mut jobs {
            for &(g, (source, bias), vertices, stride) in &job.positions {
                unsafe {
                    let constants = [vertices, stride, bias as u32, u32::from(safe)];
                    l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, base + at);
                    l.list.Dispatch(vertices.div_ceil(64).max(1), 1, 1);
                    job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = base + at;
                }
                at += (u64::from(vertices) * 12).next_multiple_of(256);
                EVENTS[EV_POSITIONS].fetch_add(1, Ordering::Relaxed);
                EVENTS[EV_POSITION_VERTICES].fetch_add(u64::from(vertices), Ordering::Relaxed);
            }
        }
        if let Some(kernels) = ready.safe.as_ref() {
            if jobs.iter().any(|j| !j.vertex_checks.is_empty()) {
                kernels.vertices.bind(l);
            }
            for job in &mut jobs {
                for &(g, (source, bias), vertices, stride, format) in &job.vertex_checks {
                    unsafe {
                        let constants = [vertices, stride, bias as u32, format];
                        l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                        l.list.SetComputeRootShaderResourceView(1, source);
                        l.list.SetComputeRootUnorderedAccessView(2, base + at);
                        l.list.Dispatch(vertices.div_ceil(64).max(1), 1, 1);
                        job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = base + at;
                    }
                    at += safe_inputs::vertex_bytes(format, vertices);
                    safe_inputs::CHECKED_VERTICES.fetch_add(1, Ordering::Relaxed);
                }
            }
            if jobs.iter().any(|j| !j.index_checks.is_empty()) {
                kernels.indices.bind(l);
            }
            for job in &mut jobs {
                for &(g, (source, bias), count, size) in &job.index_checks {
                    let vertices = unsafe { job.geometries[g].Anonymous.Triangles.VertexCount };
                    unsafe {
                        let constants = [count, size, bias as u32, vertices];
                        l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                        l.list.SetComputeRootShaderResourceView(1, source);
                        l.list.SetComputeRootUnorderedAccessView(2, base + at);
                        l.list.Dispatch(safe_inputs::index_groups(size, count), 1, 1);
                        job.geometries[g].Anonymous.Triangles.IndexBuffer = base + at;
                    }
                    at += safe_inputs::index_bytes(size, count);
                    safe_inputs::CHECKED_INDICES.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        passes = true;
        written.push(out);
    } else if decoded > 0 {
        jobs.retain(|j| {
            if j.decodes.is_empty() && j.positions.is_empty() && j.vertex_checks.is_empty() && j.index_checks.is_empty() {
                return true;
            }
            lock_records().as_mut().and_then(|m| remove_record(m, j.dest));
            false
        });
    }
    let blas_first = blas_first();
    let mut tables: Vec<TopTable> = Vec::new();
    let mut rewritten = false;
    if !blas_first {
        tables = rewrite_instances(ready, l, &mut jobs, &mut written, &mut passes);
        rewritten = true;
    }
    let mut descs = Vec::new();
    let mut scratch_len = 0u64;
    let mut writes: Vec<(usize, Arc<Range>)> = Vec::new();
    let post = {
        let compactable = jobs.iter().filter(|j| j.flags & ALLOW_COMPACTION != 0).count() as u64;
        (compactable > 0).then(|| create_size_readback(compactable)).flatten()
    };
    let mut slots = 0u32;
    #[allow(clippy::type_complexity)]
    let mut tops: Vec<(u64, ID3D12Resource, u64, Option<Arc<Span>>, Option<Arc<BlasKeepAlive>>)> = Vec::new();
    {
        let order = record_order(&jobs.iter().map(|j| j.top).collect::<Vec<_>>(), blas_first);
        for k in order {
            if !rewritten && jobs[k].top {
                tables = rewrite_instances(ready, l, &mut jobs, &mut written, &mut passes);
                rewritten = true;
            }
            let job = &mut jobs[k];
            let instances = tables.iter().find(|t| t.0 == k);
            if job.top && job.count > 0 && job.array.is_none() {
                lock_records().as_mut().and_then(|m| remove_record(m, job.dest));
                continue;
            }
            if job.top && job.count > 0 && instances.is_none() {
                SkipReason::NoCopy.count();
                lock_records().as_mut().and_then(|m| remove_record(m, job.dest));
                continue;
            }
            let (mapped, asked) = {
                let m = lock_records();
                let s = m.as_ref().and_then(|m| m.get(&job.dest));
                (
                    s.map(|s| (s.top, s.size, s.resource.clone(), s.gpu, s.lease.clone())),
                    (job.flags & update_inputs::PERFORM_UPDATE != 0).then(|| update_of(s, job)),
                )
            };
            let mut flags = job.flags;
            match asked {
                Some(Ok(update)) => flags = update,
                Some(Err(why)) => {
                    match why {
                        update_inputs::NoUpdate::Without => EVENTS[EV_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed),
                        update_inputs::NoUpdate::OtherInputs => update_inputs::OTHER_INPUTS.fetch_add(1, Ordering::Relaxed),
                    };
                    flags &= !update_inputs::PERFORM_UPDATE;
                }
                None => {}
            }
            let instance_descs = instances.map_or(0, |t| unsafe { t.1.GetGPUVirtualAddress() });
            let inputs = assemble_host_inputs(job.top, flags, job.count, &job.geometries, instance_descs);
            let info = job.info;
            let updating = flags & 0x20 != 0;
            let compactable = flags & ALLOW_COMPACTION != 0;
            let in_place = |s: &(bool, u64, ID3D12Resource, u64, Option<Arc<SlabRange>>)| {
                s.0 == job.top
                    && s.4.is_some()
                    && (s.1 >= info.ResultDataMaxSizeInBytes
                        || (updating && update_inputs::Check::current().checks_source()))
            };
            let placed = match &job.block {
                Some((block, _)) => Some((block.clone(), job.dest, None)),
                None => match mapped.filter(in_place) {
                    Some(s) => {
                        EVENTS[EV_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                        Some((s.2, s.3, s.4))
                    }
                    None => SlabRange::take(info.ResultDataMaxSizeInBytes)
                        .map(|l| (l.resource.clone(), l.gpu, Some(Arc::new(l)))),
                },
            };
            let mut m = lock_records();
            let m = m.get_or_insert_with(BTreeMap::new);
            let Some((resource, gpu, lease)) = placed else {
                remove_record(m, job.dest);
                continue;
            };
            if updating
                && update_inputs::Check::current().checks_source()
                && !m.get(&job.dest).is_some_and(|s| {
                    s.gpu == gpu
                        && s.top == job.top
                        && s.updatable
                        && (!build_overlap::enabled()
                            || s.inputs == update_inputs::Inputs::of(flags, job.layout))
                })
            {
                update_inputs::MOVED.fetch_add(1, Ordering::Relaxed);
                remove_record(m, job.dest);
                continue;
            }
            let source = if updating {
                m.get(&job.dest).map(|s| s.size)
            } else {
                None
            };
            let limit = job
                .block
                .as_ref()
                .map(|b| b.1)
                .filter(|_| job.span.is_some() || build_overlap::enabled());
            let Some(dest_bytes) =
                update_inputs::output_bytes(info.ResultDataMaxSizeInBytes, source, limit)
            else {
                EVENTS[EV_LARGER].fetch_add(1, Ordering::Relaxed);
                remove_record(m, job.dest);
                continue;
            };
            let need = if updating { info.UpdateScratchDataSizeInBytes } else { info.ScratchDataSizeInBytes };
            let scratch = match job.scratch {
                Some((_, range))
                    if need > range && !update_inputs::Check::current().checks_source() =>
                {
                    EVENTS[EV_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
                    remove_record(m, job.dest);
                    continue;
                }
                Some((at, range)) if need <= range => at,
                _ => {
                    let offset = scratch_len;
                    scratch_len += need.max(1).next_multiple_of(256);
                    Scratch::Engine { offset }
                }
            };
            let size = lease.as_ref().map_or(dest_bytes, |l| l.len);
            l.keep(&resource);
            let span = job.span.clone();
            attach_span(l, &span);
            if let Some(lease) = &lease {
                l.hold(Box::new(lease.clone()));
            }
            let holds = instances.map(|t| t.2.clone());
            if let Some(h) = &holds {
                attach_keep_alive(l, h);
            }
            let ranges = instances.map(|t| t.3.clone());
            if let Some(r) = &ranges {
                l.hold(Box::new(r.clone()));
            }
            let under = instances.map(|t| t.4.clone());
            if let Some(u) = &under {
                l.structure_reach(u);
            }
            let range = if job.top {
                job.array.clone()
            } else {
                let (len, triangles) = size_position_copy(&job.geometries);
                let own = m
                    .get(&job.dest)
                    .filter(|s| s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                let range = if triangles == 0 {
                    None
                } else if let Some(own) = own {
                    POOL_TALLY[PT_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                } else {
                    claim_pool_range(len, triangles, false)
                };
                if let Some(r) = &range {
                    writes.push((k, r.clone()));
                }
                range
            };
            l.structure_write(gpu, size);
            if let Some(r) = &range {
                l.structure_write(ready.copies.gpu + r.at, r.len);
            }
            let slot = post.as_ref().filter(|_| compactable && job.flags & ALLOW_COMPACTION != 0).map(|p| {
                slots += 1;
                (p.clone(), slots - 1)
            });
            let at = slot.as_ref().map(|s| s.1);
            if job.top {
                tops.push((job.dest, resource.clone(), gpu, span.clone(), holds.clone()));
            }
            if updating && m.get(&job.dest).is_some_and(StructureRecord::resized) {
                EVENTS[EV_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            let (compacted, updated) =
                if updating { (m.get(&job.dest).and_then(|s| s.compacted.clone()), slot) } else { (slot, None) };
            let compactable = compaction::after_build(
                compactable,
                updating,
                m.get(&job.dest).is_some_and(|source| source.gpu == gpu && source.compactable),
            );
            insert_record(
                m,
                job.dest,
                StructureRecord {
                    resource,
                    gpu,
                    size,
                    lease,
                    span,
                    top: job.top,
                    updatable: flags & 0x1 != 0,
                    inputs: update_inputs::Inputs::of(flags, job.layout),
                    holds,
                    range,
                    ranges,
                    under,
                    compactable,
                    compacted,
                    updated,
                },
            );
            descs.push(Build {
                desc: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: gpu,
                    Inputs: inputs,
                    SourceAccelerationStructureData: if updating { gpu } else { 0 },
                    ScratchAccelerationStructureData: 0,
                },
                job: k,
                slot: at,
                scratch,
                scratch_bytes: need,
                dest_bytes,
            });
            let counter = match (rehydrate, job.top, updating) {
                (true, ..) => EV_REHYDRATES,
                (_, true, _) => EV_TOPS,
                (_, _, true) => EV_UPDATES,
                _ => EV_BUILDS,
            };
            EVENTS[counter].fetch_add(1, Ordering::Relaxed);
            if rehydrate {
                REHYDRATED.fetch_add(1, Ordering::Relaxed);
            }
            #[cfg(feature = "diagnostics")]
            if job.top {
                let described = Arc::new(std::mem::take(&mut job.described));
                with_diag_map(&RECENT_TLAS_INSTANCES, |m| {
                    let builds = m.entry(job.dest).or_default();
                    builds.push_front(described);
                    builds.truncate(TLAS_HISTORY_DEPTH);
                });
            } else {
                let how = match (rehydrate, updating, job.flags & 0x20 != 0) {
                    (true, ..) => "rehydrated",
                    (_, true, _) => "updated",
                    (_, false, true) => "built (an update without a structure)",
                    _ => "built",
                };
                let geometries = job
                    .geometries
                    .iter()
                    .enumerate()
                    .map(|(g, d)| {
                        let t = unsafe { d.Anonymous.Triangles };
                        GeometryInfo {
                            vertex_format: t.VertexFormat.0 as u32,
                            stride: t.VertexBuffer.StrideInBytes,
                            vertices: t.VertexCount,
                            index_format: t.IndexFormat.0 as u32,
                            indices: t.IndexCount,
                            transform: t.Transform3x4 != 0,
                            packed: job.decodes.iter().any(|x| x.0 == g),
                            quantised: job.positions.iter().any(|x| x.0 == g),
                            opaque: d.Flags.0 & 1 != 0,
                            source: job.sources[g],
                        }
                    })
                    .collect();
                with_diag_map(&BUILD_ORIGINS, |m| m.insert(job.dest, BuildOrigin { how: how.to_owned(), geometries }));
            }
        }
    }
    if !rewritten {
        rewrite_instances(ready, l, &mut jobs, &mut written, &mut passes);
    }
    if descs.is_empty() {
        return passes;
    }
    PEAK_REHYDRATE_SCRATCH.fetch_max(scratch_len, Ordering::Relaxed);
    let scratch = if scratch_len == 0 {
        None
    } else {
        let Some(scratch) = create_rt_buffer(scratch_len, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch") else {
            let mut m = lock_records();
            for build in &descs {
                m.as_mut()
                    .and_then(|m| remove_record(m, jobs[build.job].dest));
            }
            return passes;
        };
        Some(scratch)
    };
    let base = scratch.as_ref().map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });
    let mut before = vec![uav_barrier()];
    if let Some(p) = &post {
        before.push(transition(&p.resource, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS));
    }
    unsafe { l4.ResourceBarrier(&before) };
    l.used_pipeline("[layer: host ray-tracing builds]");
    if !writes.is_empty() {
        record_position_copies(&ready.copies, l, &jobs, &writes);
        passes = true;
    }
    crate::diag::card_time::own(l, "layer: ray-tracing structure builds");
    let marker = crate::diag::gpu_markers::enter_in(l, "ray-tracing structure builds");
    unsafe {
        let post_gpu = post
            .as_ref()
            .map_or(0, |p| p.resource.GetGPUVirtualAddress());
        let extra =
            build_overlap::record(&l4, &mut descs, base, post_gpu, build_overlap::enabled());
        if extra != 0 {
            OVERLAP_BARRIERS.fetch_add(extra, Ordering::Relaxed);
        }
    }
    crate::diag::gpu_markers::exit_in(l, marker);
    for (dest, resource, gpu, span, holds) in &tops {
        note_tlas_built(l, *dest, resource, *gpu, span, holds);
    }
    answer_size_requests(l, post.as_ref(), &jobs, &descs);
    if let Some(scratch) = &scratch {
        l.keep(scratch);
    }
    drop(jobs);
    passes
}

const ALLOW_COMPACTION: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;

fn create_size_readback(qwords: u64) -> Option<Arc<SizeReadback>> {
    let (resource, data) = host()?.shared_scratch(crate::memory::host_pools::Pool::RayTracing, qwords * 8).or_else(|| {
        EVENTS[EV_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        None
    })?;
    crate::host::name(&resource, || "host ray tracing: compacted sizes".into());
    unsafe { std::ptr::write_bytes(data, 0, qwords as usize * 8) };
    Some(Arc::new(SizeReadback { resource, data }))
}

fn answer_size_requests(
    l: &HostList,
    post: Option<&Arc<SizeReadback>>,
    jobs: &[BuildPlan],
    descs: &[Build],
) {
    if let Some(post) = post {
        unsafe {
            l.list.ResourceBarrier(&[
                transition(&post.resource, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
                uav_barrier(),
            ]);
        }
        l.keep(&post.resource);
    }
    let mut written: Vec<ID3D12Resource> = Vec::new();
    for Build {
        desc, job: k, slot, ..
    } in descs
    {
        let job = &jobs[*k];
        if job.posts.is_empty() {
            continue;
        }
        let (Some(post), Some(slot)) = (post, slot) else {
            let flagged = job.flags & desc.Inputs.Flags.0 as u32 & ALLOW_COMPACTION != 0;
            let why = if flagged { EV_POST_NO_BUFFER } else { EV_POST_UNFLAGGED };
            EVENTS[why].fetch_add(job.posts.len() as u64, Ordering::Relaxed);
            continue;
        };
        for &dest in &job.posts {
            if crate::memory::streamed::card_pieces::holds(dest, 8) {
                crate::memory::streamed::card_pieces::refused(crate::memory::streamed::card_pieces::Refused::PostBuild, dest, 8);
                continue;
            }
            crate::memory::buffer_objects::destination(dest as usize, 8);
            if crate::memory::regions::owned(dest as usize, 8) {
                let from = post.data as usize + 8 * *slot as usize;
                l.defer_write(dest as *mut u8, crate::submission::queue::Written::Mapped(from), 8);
                SIZE_ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).insert(dest, (post.clone(), from));
                continue;
            }
            let Some(copy) = crate::memory::shadow::find(dest, 8).filter(|c| c.left(dest) >= 8 && !c.owned() && !c.uploaded())
            else {
                EVENTS[EV_POST_NO_COPY].fetch_add(1, Ordering::Relaxed);
                continue;
            };
            copy.refresh(l, dest, 8, Ask::sized(Who::RtRange, 8));
            copy.gpu_writes(l, dest, 8);
            l.copies_into(&copy.buffer);
            unsafe { l.list.CopyBufferRegion(&copy.buffer, copy.offset(dest), &post.resource, 8 * u64::from(*slot), 8) };
            if !written.iter().any(|w| w.as_raw() == copy.buffer.as_raw()) {
                written.push(copy.buffer.clone());
            }
            EVENTS[EV_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
        }
    }
    let mut after: Vec<D3D12_RESOURCE_BARRIER> = written
        .iter()
        .map(|w| transition(w, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON))
        .collect();
    after.push(uav_barrier());
    unsafe { l.list.ResourceBarrier(&after) };
}

const DISPATCH_GROUP_LIMIT: u32 = 65535;

static TLAS_CAPACITY: Mutex<BTreeMap<u64, u32>> = Mutex::new(BTreeMap::new());

fn lock_tlas_capacity() -> std::sync::MutexGuard<'static, BTreeMap<u64, u32>> {
    TLAS_CAPACITY.lock().unwrap_or_else(|e| e.into_inner())
}

static INSTANCE_ARRAYS: Mutex<BTreeMap<u64, Arc<Range>>> = Mutex::new(BTreeMap::new());

fn lock_instance_arrays() -> std::sync::MutexGuard<'static, BTreeMap<u64, Arc<Range>>> {
    INSTANCE_ARRAYS.lock().unwrap_or_else(|e| e.into_inner())
}

fn forget_instance_arrays(at: u64, len: u64) {
    let ended: Vec<Arc<Range>> = {
        let mut a = lock_instance_arrays();
        let names: Vec<u64> = a.range(at..at + len.max(1)).map(|(&n, _)| n).collect();
        names.into_iter().filter_map(|n| a.remove(&n)).collect()
    };
    drop(ended);
}

fn assign_instance_array(job: &BuildPlan) -> Option<Arc<Range>> {
    let len = u64::from(job.count) * 4;
    if let Some(r) = lock_instance_arrays().get(&job.dest).filter(|r| r.len >= len) {
        return Some(r.clone());
    }
    let given = find_guest_range(job.dest).map_or(0, |r| r.1);
    let most = lock_tlas_capacity().range(..=given).map(|(_, &count)| count).max().unwrap_or(0);
    let made = claim_pool_range(u64::from(most.max(job.count)) * 4, 0, true);
    match &made {
        Some(r) => {
            if lock_instance_arrays().insert(job.dest, r.clone()).is_some() {
                POOL_TALLY[PT_ARRAYS_MOVED].fetch_add(1, Ordering::Relaxed);
            }
        }
        None => {
            lock_records().as_mut().and_then(|m| remove_record(m, job.dest));
        }
    }
    made
}

fn record_position_copies(copies: &PositionStore, l: &HostList, jobs: &[BuildPlan], writes: &[(usize, Arc<Range>)]) {
    l.used_pipeline("[layer: position copies]");
    crate::diag::card_time::own(l, "layer: position copies for the builds");
    copies.triangles.bind(l);
    let align = |a: u64| (a & !15, (a & 15) as u32);
    for (k, range) in writes {
        let job = &jobs[*k];
        let geometries = job.geometries.len() as u32;
        let mut first = 0u32;
        for (g, d) in job.geometries.iter().enumerate() {
            let triangles = count_triangles(d);
            let t = unsafe { d.Anonymous.Triangles };
            let index_size = match t.IndexFormat {
                DXGI_FORMAT_R16_UINT => 2,
                DXGI_FORMAT_R32_UINT => 4,
                _ => 0,
            };
            let any = if t.VertexBuffer.StartAddress != 0 { t.VertexBuffer.StartAddress } else { copies.gpu };
            let (vb, vbias) = align(any);
            let (ib, ibias) = align(if index_size != 0 && t.IndexBuffer != 0 { t.IndexBuffer } else { any });
            let (tf, tbias) = align(if t.Transform3x4 != 0 { t.Transform3x4 } else { any });
            let groups = triangles.div_ceil(64).clamp(1, DISPATCH_GROUP_LIMIT);
            let constants = [
                triangles,
                first,
                g as u32,
                geometries,
                t.VertexFormat.0 as u32,
                t.VertexBuffer.StrideInBytes as u32,
                t.VertexCount,
                vbias,
                index_size,
                ibias,
                u32::from(t.Transform3x4 != 0),
                tbias,
                groups * 64,
                0,
                0,
                0,
            ];
            unsafe {
                l.list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootShaderResourceView(1, vb);
                l.list.SetComputeRootShaderResourceView(2, ib);
                l.list.SetComputeRootShaderResourceView(3, tf);
                l.list.SetComputeRootUnorderedAccessView(4, copies.gpu + range.at);
                l.list.Dispatch(groups, 1, 1);
            }
            first += triangles;
        }
        l.hold(Box::new(range.clone()));
        POOL_TALLY[PT_WRITTEN].fetch_add(1, Ordering::Relaxed);
        POOL_TALLY[PT_TRIANGLES].fetch_add(u64::from(first), Ordering::Relaxed);
    }
}

#[cfg(feature = "diagnostics")]
fn tally_instances(described: &[[u32; 16]], table: &[u64], offsets: &[u32]) {
    let (mut with, mut without) = (0u64, 0u64);
    let mut unnamed: Vec<u64> = Vec::new();
    for d in described {
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        if bottom == 0 {
            continue;
        }
        let (mut lo, mut hi) = (0, offsets.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if table[2 * mid] < bottom {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < offsets.len() && table[2 * lo] == bottom {
            if offsets[lo] != NO_POSITION_COPY {
                with += 1;
            } else {
                without += 1;
            }
        } else {
            unnamed.push(bottom);
        }
    }
    POOL_TALLY[PT_WITH].fetch_add(with, Ordering::Relaxed);
    POOL_TALLY[PT_WITHOUT].fetch_add(without, Ordering::Relaxed);
    if !unnamed.is_empty() {
        let n = self::with_diag_map(&RECLAIMED_NAMES, |e| unnamed.iter().filter(|a| e.contains_key(a)).count());
        EVENTS[EV_NAMED_ENDED].fetch_add(n as u64, Ordering::Relaxed);
    }
}

fn bottom_then_top_barrier() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_RT_BUILD_BARRIER").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "host ray tracing: a top-level build waits for the bottom-level builds before it in the same call (a UAV              barrier between them; KELVAROQ_RT_BUILD_BARRIER=0: back to back, as before)"
        );
        on
    })
}

fn barriers_before(tops: impl Iterator<Item = bool>, on: bool) -> Vec<bool> {
    let mut bottom_built = false;
    tops.map(|top| {
        let wait = on && top && bottom_built;
        if wait {
            bottom_built = false;
        }
        bottom_built |= !top;
        wait
    })
    .collect()
}

static BOTTOM_THEN_TOP: AtomicU64 = AtomicU64::new(0);

fn note_bottom_then_top() {
    if BOTTOM_THEN_TOP.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!("host ray tracing: the first top-level build after bottom-level builds of its call, a barrier between them");
    }
}

fn uav_barrier() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    }
}

struct Kernel {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

impl Kernel {
    fn bind(&self, l: &HostList) {
        unsafe {
            l.list.SetComputeRootSignature(&self.root);
            l.list.SetPipelineState(&self.pso);
        }
    }
}

struct KernelLayout {
    constants: u32,
    srvs: u32,
    uavs: u32,
}

const DECODE_LAYOUT: KernelLayout = KernelLayout { constants: 4, srvs: 1, uavs: 1 };
const PACKED_LAYOUT: KernelLayout = KernelLayout { constants: 8, srvs: 1, uavs: 1 };
const INSTANCES_LAYOUT: KernelLayout = KernelLayout { constants: 4, srvs: 3, uavs: 3 };
const TRIANGLES_LAYOUT: KernelLayout = KernelLayout { constants: 16, srvs: 3, uavs: 1 };
const COPY_LAYOUT: KernelLayout = KernelLayout { constants: 4, srvs: 0, uavs: 1 };

fn compile_kernel(device: &ID3D12Device, what: &str, source: &str, shape: &KernelLayout) -> Option<Kernel> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if compiled.is_err() {
        let text = errors.map(|e| {
            let b = unsafe { std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize()) };
            String::from_utf8_lossy(b).into_owned()
        });
        tracing::warn!(what, errors = text.unwrap_or_default(), "host ray tracing: a pass of ours does not compile");
        return None;
    }
    let code = code?;
    let bytes = unsafe {
        std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize())
    };
    kernel_from_bytes(device, what, bytes, shape)
}

fn kernel_from_bytes(
    device: &ID3D12Device,
    what: &str,
    bytes: &[u8],
    shape: &KernelLayout,
) -> Option<Kernel> {
    let mut params = vec![crate::host::root_param_constants(0, shape.constants)];
    params.extend((0..shape.srvs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, r)));
    params.extend((0..shape.uavs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, r)));
    let root = crate::host::root_signature_from_params(device, &params).ok()?;
    let pso = unsafe {
        crate::diag::start_memory::watch(crate::diag::start_memory::Made::Own, || format!("the ray-tracing structures' pass {what}"), || device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
            ..Default::default()
        }))
    };
    match pso {
        Ok(pso) => Some(Kernel { root, pso }),
        Err(e) => {
            tracing::warn!(what, error = %e, "host ray tracing: a pass of ours has no pipeline");
            None
        }
    }
}

fn size_decoded_indices(triangles: u32) -> u64 {
    (u64::from(triangles.div_ceil(2)) * 12).next_multiple_of(256)
}

const DECODE: &str = r"
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint vertices; uint measured; uint unused0; uint unused1; uint unused2; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
bool inside(uint o, uint n) { return measured == 0u || (o <= measured && n <= measured - o); }
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint first, uint words) {
    if (t >= triangles || t >= words) return uint3(0u, 0u, 0u);
    if (!inside(first + 4u * t, 4u)) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + first + 4u * t);
    if (!inside(12u + 16u * (tri >> 21), 8u)) return uint3(0u, 0u, 0u);
    uint2 rec = ib.Load2(bias + 12u + 16u * (tri >> 21));
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint at = first + 4u * words;
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    uint last = at + 2u * (base + max(c0, max(c1, c2)));
    if (!inside(last, 2u)) return uint3(0u, 0u, 0u);
    uint3 i = uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
    if (vertices != 0u && (i.x >= vertices || i.y >= vertices || i.z >= vertices)) return uint3(0u, 0u, 0u);
    return i;
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    // Triangle dwords that cannot fit in the measured bytes are none at all: no read past them.
    if (measured != 0u && words > measured / 4u) words = 0u;
    uint first = 12u + 16u * blocks;
    uint3 a = corners(2u * p, first, words);
    uint3 b = corners(2u * p + 1u, first, words);
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";

const QUANTISED_HEADER_BYTES: u64 = 32;

#[cfg(feature = "diagnostics")]
fn dequantise_vertex(header: &[u32; 8], d0: u32, d1: u32) -> [f64; 3] {
    let q = [d0 >> 8, ((d1 & 0xFFFF) << 8) | (d0 & 0xFF), d1 >> 16];
    let p: [f32; 3] = std::array::from_fn(|i| q[i] as f32 * f32::from_bits(header[4 + i]) + f32::from_bits(header[i]));
    let p = p.map(f64::from);
    match header[3] {
        0 => [p[2], p[1], p[0]],
        1 => [p[1], p[2], p[0]],
        _ => p,
    }
}

const POSITIONS: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint check; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint4 head = vb.Load4(bias);
    float3 offset = asfloat(head.xyz);
    float3 scale = asfloat(vb.Load3(bias + 16u));
    uint2 d = vb.Load2(bias + 32u + stride * v);
    float3 q = float3(float(d.x >> 8), float(((d.y & 0xFFFFu) << 8) | (d.x & 0xFFu)), float(d.y >> 16));
    float3 p = q * scale + offset;
    float3 o = head.w == 0u ? p.zyx : (head.w == 1u ? p.yzx : p);
    uint3 bits = asuint(o);
    uint3 size = bits & 0x7FFFFFFFu;
    if (check != 0u && (size.x > 0x501502F9u || size.y > 0x501502F9u || size.z > 0x501502F9u)) {
        bits = uint3(0x7FC00000u, 0x7FC00000u, 0x7FC00000u);
    }
    outb.Store3(12u * v, bits);
}
";

const INSTANCES: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint check; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    // Of the flags byte only the four D3D12 instance flags: the title's can hold 0xC0.
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    uint4 big = uint4(0x501502F9u, 0x501502F9u, 0x501502F9u, 0x501502F9u);
    if (check != 0u && (any((d0 & 0x7FFFFFFFu) > big) || any((d1 & 0x7FFFFFFFu) > big) || any((d2 & 0x7FFFFFFFu) > big))) {
        d0 = uint4(0u, 0u, 0u, 0u);
        d1 = uint4(0u, 0u, 0u, 0u);
        d2 = uint4(0u, 0u, 0u, 0u);
        d3.x &= 0x00FFFFFFu;
        d3.zw = uint2(0u, 0u);
        blas = uint2(0u, 0u);
    }
    if (blas.x != 0u || blas.y != 0u) {
        uint lo = 0u;
        uint hi = entries;
        while (lo < hi) {
            uint mid = (lo + hi) / 2u;
            if (before(table.Load2(16u * mid), blas)) lo = mid + 1u; else hi = mid;
        }
        bool found = false;
        if (lo < entries) {
            uint2 k = table.Load2(16u * lo);
            found = k.x == blas.x && k.y == blas.y;
        }
        if (found) {
            d3.zw = table.Load2(16u * lo + 8u);
            copy = copies.Load(4u * lo);
        } else {
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(0, 1u, was);
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

const TRIANGLES: &str = r"
cbuffer C : register(b0) {
    uint triangles; uint first; uint geometry; uint geometries;
    uint format; uint stride; uint vertices; uint vbias;
    uint index_size; uint ibias; uint transform; uint tbias;
    uint threads; uint unused0; uint unused1; uint unused2;
};
ByteAddressBuffer vb : register(t0);
ByteAddressBuffer ib : register(t1);
ByteAddressBuffer tf : register(t2);
RWByteAddressBuffer outb : register(u0);
uint byte_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 3u) * 8u)) & 0xFFu; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
float unorm16(uint h) { return float(h) / 65535.0; }
float snorm16(uint h) { return max(float(asint(h << 16u) >> 16) / 32767.0, -1.0); }
float unorm8(uint b) { return float(b) / 255.0; }
float snorm8(uint b) { return max(float(asint(b << 24u) >> 24) / 127.0, -1.0); }
float3 vertex(uint v) {
    uint a = vbias + stride * min(v, vertices - 1u);
    if (format == 6u) return asfloat(vb.Load3(a));
    if (format == 10u) return f16tof32(uint3(half_at(a), half_at(a + 2u), half_at(a + 4u)));
    if (format == 34u) return float3(f16tof32(uint2(half_at(a), half_at(a + 2u))), 0.0);
    if (format == 13u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), snorm16(half_at(a + 4u)));
    if (format == 37u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), 0.0);
    if (format == 11u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), unorm16(half_at(a + 4u)));
    if (format == 35u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), 0.0);
    if (format == 24u) {
        uint w = vb.Load(a);
        return float3(float(w & 0x3FFu), float((w >> 10) & 0x3FFu), float((w >> 20) & 0x3FFu)) / 1023.0;
    }
    if (format == 28u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), unorm8(byte_at(a + 2u)));
    if (format == 31u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), snorm8(byte_at(a + 2u)));
    if (format == 49u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), 0.0);
    if (format == 51u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), 0.0);
    return float3(0.0, 0.0, 0.0);
}
uint index_of(uint k) {
    if (index_size == 0u) return k;
    if (index_size == 2u) {
        uint a = ibias + 2u * k;
        return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
    }
    return ib.Load(ibias + 4u * k);
}
float3 placed(float3 p) {
    if (transform == 0u) return p;
    float4 r0 = asfloat(tf.Load4(tbias));
    float4 r1 = asfloat(tf.Load4(tbias + 16u));
    float4 r2 = asfloat(tf.Load4(tbias + 32u));
    return float3(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0u) {
        if (geometry == 0u) outb.Store(0u, geometries);
        outb.Store(4u + 4u * geometry, first);
        if (geometry + 1u == geometries) outb.Store(8u + 4u * geometry, first + triangles);
    }
    uint area = 4u * (geometries + 2u);
    for (uint t = id.x; t < triangles; t += threads) {
        float3 p0 = placed(vertex(index_of(3u * t)));
        float3 p1 = placed(vertex(index_of(3u * t + 1u)));
        float3 p2 = placed(vertex(index_of(3u * t + 2u)));
        uint at = area + 36u * (first + t);
        outb.Store3(at, asuint(p0));
        outb.Store3(at + 12u, asuint(p1));
        outb.Store3(at + 24u, asuint(p2));
    }
}
";

const COPY: &str = include_str!("structures/position_copy.hlsl");

#[cfg(feature = "diagnostics")]
#[derive(Clone)]
struct GeometryInfo {
    vertex_format: u32,
    stride: u64,
    vertices: u32,
    index_format: u32,
    indices: u32,
    transform: bool,
    packed: bool,
    quantised: bool,
    opaque: bool,
    source: TriangleSource,
}

#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct TriangleSource {
    vertices_at: u64,
    indices_at: u64,
    transform_at: u64,
    stride: u64,
    vertex_format: u32,
    index_format: u32,
    swap: bool,
    vertices: u32,
    indices: u32,
}

#[cfg(feature = "diagnostics")]
struct BuildOrigin {
    how: String,
    geometries: Vec<GeometryInfo>,
}

#[cfg(feature = "diagnostics")]
static BUILD_ORIGINS: Mutex<Option<HashMap<u64, BuildOrigin>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
static RECLAIMED_NAMES: Mutex<Option<HashMap<u64, ()>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
static RECENT_TLAS_INSTANCES: Mutex<Option<HashMap<u64, std::collections::VecDeque<Arc<Vec<[u32; 16]>>>>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
const TLAS_HISTORY_DEPTH: usize = 192;
#[cfg(feature = "diagnostics")]
static LAST_BOUND_TLAS: Mutex<Option<HashMap<(usize, u32), u64>>> = Mutex::new(None);

#[cfg(feature = "diagnostics")]
const LF_STRUCTURES: usize = 0;
#[cfg(feature = "diagnostics")]
const LF_LEAVES: usize = 1;
#[cfg(feature = "diagnostics")]
const LF_OPAQUE: usize = 2;
#[cfg(feature = "diagnostics")]
const LF_LEAF_ONLY: usize = 3;
#[cfg(feature = "diagnostics")]
const LF_GEOMETRY_ONLY: usize = 4;
#[cfg(feature = "diagnostics")]
const LF_NO_GEOMETRY: usize = 5;
#[cfg(feature = "diagnostics")]
const LF_UNREADABLE: usize = 6;
#[cfg(feature = "diagnostics")]
const LF_TAKEN: usize = 7;
#[cfg(feature = "diagnostics")]
static LEAF_FLAG_TALLY: [[AtomicU64; 8]; 2] = [const { [const { AtomicU64::new(0) }; 8] }; 2];
#[cfg(feature = "diagnostics")]
static OPACITY_MISMATCHES: Mutex<(Vec<String>, usize)> = Mutex::new((Vec::new(), 0));
#[cfg(feature = "diagnostics")]
const MISMATCHED_KEPT: usize = 8;
#[cfg(feature = "diagnostics")]
const LEAF_COUNT_CAP: u32 = 1 << 22;

#[cfg(feature = "diagnostics")]
fn check_leaf_opacity(job: &BuildPlan, desc: u64, cpu: u64, i: u64) {
    let add = |k: usize, v: u64| {
        for c in &LEAF_FLAG_TALLY {
            c[k].fetch_add(v, Ordering::Relaxed);
        }
    };
    let taken = |at: u64, len: usize| crate::memory::regions::touches_taken(at as usize, len);
    let geometry_opaque: Vec<bool> = job.geometries.iter().map(|g| g.Flags.0 & 1 != 0).collect();
    let source = read_guest_value::<u64>(desc + 0x20).unwrap_or(0);
    let header = if cpu != 0 { read_guest_value::<u64>(cpu + 8 * i).unwrap_or(0) } else { source };
    if header != 0 && taken(header, 0x38) {
        add(LF_TAKEN, 1);
        return;
    }
    let Some(h) = read_guest_value::<[u32; 14]>(header) else {
        add(LF_UNREADABLE, 1);
        return;
    };
    let (leaves, base) = (h[3], h[13]);
    if source == 0 || leaves > LEAF_COUNT_CAP {
        add(LF_UNREADABLE, 1);
        return;
    }
    let mut bytes = Vec::new();
    let (mut opaque, mut leaf_only, mut geometry_only, mut none) = (0u64, 0u64, 0u64, 0u64);
    for g in 0..leaves.div_ceil(2048) {
        let n = (leaves - g * 2048).min(2048) as usize;
        let at = source + u64::from(base) + u64::from(g) * 0x20000;
        if taken(at, 4 * n) {
            add(LF_TAKEN, 1);
            return;
        }
        bytes.resize(4 * n, 0);
        if !crate::host::read_title(at as *const u8, &mut bytes) {
            add(LF_UNREADABLE, 1);
            return;
        }
        for l in 0..n {
            let geometry = u32::from_le_bytes([bytes[3 * l], bytes[3 * l + 1], bytes[3 * l + 2], 0]);
            let leaf = bytes[3 * n + l] & 1 != 0;
            opaque += u64::from(leaf);
            match geometry_opaque.get(geometry as usize) {
                None => none += 1,
                Some(&g) if g != leaf => {
                    if leaf {
                        leaf_only += 1;
                    } else {
                        geometry_only += 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
    add(LF_STRUCTURES, 1);
    add(LF_LEAVES, u64::from(leaves));
    add(LF_OPAQUE, opaque);
    add(LF_LEAF_ONLY, leaf_only);
    add(LF_GEOMETRY_ONLY, geometry_only);
    add(LF_NO_GEOMETRY, none);
    if leaf_only + geometry_only > 0 {
        let mut m = OPACITY_MISMATCHES.lock().unwrap_or_else(|e| e.into_inner());
        if m.0.len() < MISMATCHED_KEPT {
            m.0.push(format!(
                "    structure {:#x}: {} geometries ({} opaque), {leaves} leaves ({opaque} opaque), {} differ from their \
                 geometry's flag: {leaf_only} leaf opaque and geometry not, {geometry_only} geometry opaque and leaf \
                 not; {none} name no geometry",
                job.dest,
                geometry_opaque.len(),
                geometry_opaque.iter().filter(|&&o| o).count(),
                leaf_only + geometry_only,
            ));
        }
    }
}

#[cfg(feature = "diagnostics")]
fn with_diag_map<K, V, R>(m: &Mutex<Option<HashMap<K, V>>>, f: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
    f(m.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

#[cfg(feature = "diagnostics")]
fn describe_samples(counts: *mut u32, program: usize, hash: u64, n: usize, k: usize, label: &str) -> Vec<String> {
    use kelvaroq_shader::emit::sites::{SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES};
    if n as u32 >= SAMPLE_SITES {
        return Vec::new();
    }
    let area = (SAMPLES_AT + n as u32 * SITE_SAMPLES) as usize;
    let dword = |i: usize| unsafe { counts.add(i).read_volatile() };
    let f = |w: u32| f32::from_bits(w);
    let bound = with_diag_map(&LAST_BOUND_TLAS, |m| m.get(&(program, k as u32)).copied());
    let mut lines = Vec::new();
    let mut named: Vec<(MatchedInstance, u32)> = Vec::new();
    let first = area + 1;
    let seen = dword(area);
    let records = seen.min(SAMPLES_KEPT) as usize;
    if seen > 0 {
        lines.push(format!("    {hash:016x} {label}, committed hit: {seen} lanes, the first {records}:"));
    }
    for r in 0..records {
        let w: Vec<u32> = (0..SAMPLE_DWORDS as usize).map(|i| dword(first + r * SAMPLE_DWORDS as usize + i)).collect();
        lines.push(format!(
            "      origin ({}, {}, {}) direction ({}, {}, {}) t min {} t max {}; query: t {} instance index {} ID {} \
             geometry {} primitive {} {} face",
            f(w[0]),
            f(w[1]),
            f(w[2]),
            f(w[3]),
            f(w[4]),
            f(w[5]),
            f(w[6]),
            f(w[7]),
            f(w[8]),
            w[9],
            w[10],
            w[11],
            w[12],
            if w[13] != 0 { "front" } else { "back" }
        ));
        let (index, id, geometry) = (w[9], w[10], w[11]);
        let Some(found) = match_instance(bound, index, id) else {
            lines.push(format!("        instance index {index} ID {id}: no kept build of a top level has that ID at that index"));
            continue;
        };
        lines.push(format!("        instance index {index} ID {id}: {}; {}", found.at(), verify_hit(&found, &w)));
        if !named.iter().any(|(n, g)| n.top == found.top && n.back == found.back && n.index == index && *g == geometry) {
            named.push((found, geometry));
        }
    }
    unsafe { counts.add(area).write_volatile(0) };
    if named.is_empty() {
        return lines;
    }
    lines.push(match bound {
        Some(top) => format!("      top level last bound to this view: {top:#x}"),
        None => "      (no top level bound to this site's view is known)".to_owned(),
    });
    for (found, geometry) in named {
        let d = found.d;
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        let rows: Vec<String> = (0..3)
            .map(|r| format!("({}, {}, {}, {})", f(d[4 * r]), f(d[4 * r + 1]), f(d[4 * r + 2]), f(d[4 * r + 3])))
            .collect();
        lines.push(format!(
            "      instance {} ({}): transform {}; ID {} mask {:#x} contribution {} flags {:#x}; bottom level {bottom:#x}",
            found.index,
            found.at(),
            rows.join(" "),
            d[12] & 0xFF_FFFF,
            d[12] >> 24,
            d[13] & 0xFF_FFFF,
            d[13] >> 24,
        ));
        let Some(m) = with_diag_map(&BUILD_ORIGINS, |m| m.get(&bottom).map(|m| (m.how.clone(), m.geometries.clone()))) else {
            lines.push("        bottom level: no host structure is known at that address".to_owned());
            continue;
        };
        let m = BuildOrigin { how: m.0, geometries: m.1 };
        let g = match m.geometries.get(geometry as usize) {
            Some(g) => format!(
                "geometry {geometry}: vertex format {}{} stride {} vertices {}, index format {}{} indices {}, {}, {}; in \
                 title memory: vertices at {:#x}, indices at {:#x} (format {}{}), transform {}",
                g.vertex_format,
                if g.quantised { " (decoded from the quantised format 16)" } else { "" },
                g.stride,
                g.vertices,
                g.index_format,
                if g.packed { " (decoded from the packed format)" } else { "" },
                g.indices,
                if g.transform { "a Transform3x4" } else { "no transform" },
                if g.opaque { "opaque" } else { "not opaque" },
                g.source.vertices_at,
                g.source.indices_at,
                g.source.index_format,
                if g.source.swap { ", corners 0 and 2 swapped" } else { "" },
                if g.source.transform_at != 0 { format!("at {:#x}", g.source.transform_at) } else { "none".to_owned() },
            ),
            None => format!("geometry {geometry}: not among them"),
        };
        lines.push(format!("        bottom level: {}, {} geometries; {g}", m.how, m.geometries.len()));
    }
    lines
}

#[cfg(feature = "diagnostics")]
struct MatchedInstance {
    top: u64,
    back: usize,
    with_id: usize,
    alike: bool,
    kept: usize,
    index: u32,
    bound: bool,
    d: [u32; 16],
}

#[cfg(feature = "diagnostics")]
impl MatchedInstance {
    fn at(&self) -> String {
        format!(
            "{} of top level {:#x}{} ({} of its {} kept builds have that ID there{})",
            if self.back == 0 { "the last build".to_owned() } else { format!("{} builds before the last", self.back) },
            self.top,
            if self.bound { "" } else { ", not the one last bound to this view" },
            self.with_id,
            self.kept,
            if self.with_id < 2 {
                ""
            } else if self.alike {
                ", all with the same description"
            } else {
                ", not all with the same description"
            },
        )
    }
}

#[cfg(feature = "diagnostics")]
fn match_instance(bound: Option<u64>, index: u32, id: u32) -> Option<MatchedInstance> {
    with_diag_map(&RECENT_TLAS_INSTANCES, |m| {
        let mut others: Vec<u64> = m.keys().copied().filter(|&t| Some(t) != bound).collect();
        others.sort_unstable();
        bound.into_iter().chain(others).find_map(|top| {
            let builds = m.get(&top)?;
            let at = |b: &Arc<Vec<[u32; 16]>>| b.get(index as usize).filter(|d| d[12] & 0xFF_FFFF == id).copied();
            let (back, d) = builds.iter().enumerate().find_map(|(i, b)| at(b).map(|d| (i, d)))?;
            Some(MatchedInstance {
                top,
                back,
                with_id: builds.iter().filter(|b| at(*b).is_some()).count(),
                alike: builds.iter().filter_map(at).all(|other| other == d),
                kept: builds.len(),
                index,
                bound: Some(top) == bound,
                d,
            })
        })
    })
}

#[cfg(feature = "diagnostics")]
fn verify_hit(found: &MatchedInstance, w: &[u32]) -> String {
    let f = |i: usize| f64::from(f32::from_bits(w[i]));
    let (geometry, primitive) = (w[11], w[12]);
    let bottom = u64::from(found.d[14]) | u64::from(found.d[15]) << 32;
    let source = with_diag_map(&BUILD_ORIGINS, |m| m.get(&bottom).map(|m| m.geometries.get(geometry as usize).map(|g| g.source)));
    let source = match source {
        None => return format!("triangle: no host structure is known at the bottom level's address {bottom:#x}"),
        Some(None) => return format!("triangle: geometry {geometry} is not among the bottom level's"),
        Some(Some(s)) => s,
    };
    let (indices, v) = match read_triangle(&source, primitive) {
        Ok(t) => t,
        Err(e) => return format!("triangle (geometry {geometry} primitive {primitive}): {e}"),
    };
    let instance: [f64; 12] = std::array::from_fn(|i| f64::from(f32::from_bits(found.d[i])));
    let world = v.map(|p| apply_transform(&instance, p));
    let (o, d, t_min, t_max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)], f(6), f(7));
    let cpu = match intersect_ray(o, d, world) {
        None => "no intersection".to_owned(),
        Some((t, b1, b2, clockwise)) => {
            let front = clockwise ^ (linear_determinant(&instance) < 0.0) ^ (found.d[13] >> 24 & 2 != 0);
            format!(
                "t {t:.6}{} (barycentrics {b1:.4}, {b2:.4}) {} face",
                if t < t_min || t > t_max { ", outside t min..t max" } else { "" },
                if front { "front" } else { "back" }
            )
        }
    };
    let p = |p: [f64; 3]| format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2]);
    format!(
        "triangle (geometry {geometry} primitive {primitive}, indices {} {} {}; world-space vertices from title memory \
         as it holds them now) {} {} {}; CPU: {cpu}; query: t {} {} face",
        indices[0],
        indices[1],
        indices[2],
        p(world[0]),
        p(world[1]),
        p(world[2]),
        f32::from_bits(w[8]),
        if w[13] != 0 { "front" } else { "back" },
    )
}

#[cfg(feature = "diagnostics")]
fn read_triangle(s: &TriangleSource, p: u32) -> Result<([u32; 3], [[f64; 3]; 3]), String> {
    let triangles = if s.index_format == 0 { s.vertices / 3 } else { s.indices / 3 };
    if p >= triangles {
        return Err(format!("primitive {p} is past the geometry's {triangles} triangles"));
    }
    let unreadable = |at: u64| format!("indices at {at:#x} not readable");
    let i: [u32; 3] = match s.index_format {
        0 => [3 * p, 3 * p + 1, 3 * p + 2],
        57 => {
            let at = s.indices_at + 6 * u64::from(p);
            read_guest_value::<[u16; 3]>(at).ok_or_else(|| unreadable(at))?.map(u32::from)
        }
        42 => {
            let at = s.indices_at + 12 * u64::from(p);
            read_guest_value::<[u32; 3]>(at).ok_or_else(|| unreadable(at))?
        }
        53 => read_packed_indices(s, p)?,
        other => return Err(format!("index format {other} not decoded")),
    };
    if size_component(s.vertex_format).is_none() {
        return Err(format!("vertex format {} not decoded", s.vertex_format));
    }
    let header = if s.vertex_format == 16 {
        let at = s.vertices_at.saturating_sub(QUANTISED_HEADER_BYTES);
        Some(read_guest_value::<[u32; 8]>(at).ok_or_else(|| format!("the format 16 header at {at:#x} not readable"))?)
    } else {
        None
    };
    let mut v = [[0.0; 3]; 3];
    for (c, &x) in i.iter().enumerate() {
        if x >= s.vertices {
            return Err(format!("indices {i:?}: {x} is past the geometry's {} vertices", s.vertices));
        }
        let at = s.vertices_at + s.stride * u64::from(x);
        let mut b = [0u8; 12];
        if at == 0 || !crate::host::read_title(at as *const u8, &mut b[..size_vertex(s.vertex_format) as usize]) {
            return Err(format!("indices {i:?}: vertex {x} at {at:#x} not readable"));
        }
        v[c] = match &header {
            Some(h) => {
                let d = |k: usize| u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
                dequantise_vertex(h, d(0), d(1))
            }
            None => decode_position(s.vertex_format, &b)
                .ok_or_else(|| format!("vertex format {} not decoded", s.vertex_format))?,
        };
    }
    if s.transform_at != 0 {
        let t = read_guest_value::<[f32; 12]>(s.transform_at)
            .ok_or_else(|| format!("the Transform3x4 at {:#x} not readable", s.transform_at))?;
        let m = t.map(f64::from);
        v = v.map(|x| apply_transform(&m, x));
    }
    Ok((i, v))
}

#[cfg(feature = "diagnostics")]
fn read_packed_indices(s: &TriangleSource, p: u32) -> Result<[u32; 3], String> {
    let ib = s.indices_at;
    let unreadable = |at: u64| format!("packed indices: {at:#x} not readable");
    let [head, words] = read_guest_value::<[u32; 2]>(ib).ok_or_else(|| unreadable(ib))?;
    if p >= words {
        return Err(format!(
            "primitive {p} is past the packed buffer's {words} triangle dwords (decoded as 0 0 0, an inactive triangle)"
        ));
    }
    let first = ib + 12 + 16 * u64::from(head & 0x1_FFFF);
    let tri_at = first + 4 * u64::from(p);
    let tri = read_guest_value::<u32>(tri_at).ok_or_else(|| unreadable(tri_at))?;
    let record_at = ib + 12 + 16 * u64::from(tri >> 21);
    let record = read_guest_value::<[u32; 2]>(record_at).ok_or_else(|| unreadable(record_at))?;
    let base = u64::from((((record[0] >> 14) & 1) << 16) | (record[1] & 0xFFFF));
    let at = first + 4 * u64::from(words);
    let mut c = [tri & 0x7F, (tri >> 7) & 0x7F, (tri >> 14) & 0x7F];
    if s.swap {
        c.swap(0, 2);
    }
    let mut i = [0u32; 3];
    for (k, corner) in c.into_iter().enumerate() {
        let a = at + 2 * (base + u64::from(corner));
        i[k] = u32::from(read_guest_value::<u16>(a).ok_or_else(|| unreadable(a))?);
    }
    Ok(i)
}

#[cfg(feature = "diagnostics")]
fn decode_position(format: u32, b: &[u8; 12]) -> Option<[f64; 3]> {
    let u16at = |i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let float = |i: usize| f64::from(f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]));
    let float16 = |i: usize| half_to_f64(u16at(i));
    let unorm16 = |i: usize| f64::from(u16at(i)) / 65535.0;
    let snorm16 = |i: usize| (f64::from(u16at(i) as i16) / 32767.0).max(-1.0);
    let unorm8 = |i: usize| f64::from(b[i]) / 255.0;
    let snorm8 = |i: usize| (f64::from(b[i] as i8) / 127.0).max(-1.0);
    let (n, c): (usize, &dyn Fn(usize) -> f64) = match format {
        6 => (3, &float),
        10 => (3, &float16),
        34 => (2, &float16),
        13 => (3, &snorm16),
        37 => (2, &snorm16),
        11 => (3, &unorm16),
        35 => (2, &unorm16),
        28 => (3, &unorm8),
        49 => (2, &unorm8),
        31 => (3, &snorm8),
        51 => (2, &snorm8),
        24 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            return Some([0, 10, 20].map(|s| f64::from((w >> s) & 0x3FF) / 1023.0));
        }
        _ => return None,
    };
    Some(std::array::from_fn(|i| if i < n { c(i) } else { 0.0 }))
}

#[cfg(feature = "diagnostics")]
fn half_to_f64(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((h >> 10) & 0x1F);
    let mantissa = f64::from(h & 0x3FF);
    sign * match exponent {
        0 => mantissa * 2f64.powi(-24),
        31 if mantissa == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f64.powi(e - 15),
    }
}

#[cfg(feature = "diagnostics")]
fn apply_transform(m: &[f64; 12], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3])
}

#[cfg(feature = "diagnostics")]
fn linear_determinant(m: &[f64; 12]) -> f64 {
    dot_product([m[0], m[1], m[2]], cross_product([m[4], m[5], m[6]], [m[8], m[9], m[10]]))
}

#[cfg(feature = "diagnostics")]
fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(feature = "diagnostics")]
fn dot_product(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(feature = "diagnostics")]
fn cross_product(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(feature = "diagnostics")]
fn intersect_ray(o: [f64; 3], d: [f64; 3], v: [[f64; 3]; 3]) -> Option<(f64, f64, f64, bool)> {
    let (e1, e2) = (subtract(v[1], v[0]), subtract(v[2], v[0]));
    let p = cross_product(d, e2);
    let det = dot_product(e1, p);
    if det == 0.0 {
        return None;
    }
    let s = subtract(o, v[0]);
    let b1 = dot_product(s, p) / det;
    let q = cross_product(s, e1);
    let b2 = dot_product(d, q) / det;
    if !(0.0..=1.0).contains(&b1) || b2 < 0.0 || b1 + b2 > 1.0 {
        return None;
    }
    Some((dot_product(e2, q) / det, b1, b2, det > 0.0))
}

#[cfg(feature = "diagnostics")]
fn report_positions(frames: f64, delta: &[u32]) {
    let x: Vec<u64> = POOL_TALLY.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let per = |i: usize| x[i] as f64 / frames;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let Some((size, used, most, copies, copy_bytes, triangles, arrays, array_bytes)) = lock_allocator()
        .as_ref()
        .map(|p| (p.size, p.used, p.most, p.copies, p.copy_bytes, p.triangles, p.arrays, p.array_bytes))
    else {
        return;
    };
    let d = |i: u32| delta.get((POSITION_COUNTS_AT + i) as usize).copied().unwrap_or(0);
    let blocks: Vec<String> = ["site 1", "sites 2 and 5", "site 3", "sites 4 and 6"]
        .iter()
        .enumerate()
        .map(|(b, name)| {
            let b = 3 * b as u32;
            format!(
                "{name}: lanes {:.0}, with positions {:.0}, normals of length 0 {:.0}",
                f64::from(d(b)) / frames,
                f64::from(d(b + 1)) / frames,
                f64::from(d(b + 2)) / frames
            )
        })
        .collect();
    tracing::debug!(
        "  host ray tracing, vertex positions: pool {:.0} MB, {:.1} MB in use, at most {:.1} \
         MB; copies alive {copies} ({:.1} MB, {triangles} triangles), instance arrays alive {arrays} ({:.2} MB); per \
         frame: copies written {:.2} (in their own range again {:.2}) with {:.0} triangles, copies of a copy {:.2}, \
         copies refused (no room) {:.2}, instance arrays written {:.2}, arrays refused (no room: no host top level) \
         {:.2}, arrays made anew at another place for a top level that had one {:.2} (must be 0); instances whose bottom level has a copy {:.1}, whose bottom level has a host structure without one \
         {:.1}; read by replacements, lanes per frame: {}; at the facing test {:.0}, passing it {:.0}",
        mb(size),
        mb(used),
        mb(most),
        mb(copy_bytes),
        mb(array_bytes),
        per(PT_WRITTEN),
        per(PT_IN_PLACE),
        per(PT_TRIANGLES),
        per(PT_COPIED),
        per(PT_REFUSED),
        per(PT_ARRAYS),
        per(PT_ARRAYS_REFUSED),
        per(PT_ARRAYS_MOVED),
        per(PT_WITH),
        per(PT_WITHOUT),
        blocks.join("; "),
        f64::from(d(12)) / frames,
        f64::from(d(13)) / frames,
    );
}

#[cfg(feature = "diagnostics")]
static PREVIOUS_COUNTS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[cfg(feature = "diagnostics")]
static PREVIOUS_ALLOC_FAILURES: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let c: Vec<u64> = EVENTS.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let pc: Vec<Vec<u64>> = PROGRAM_TALLY.iter().map(|p| p.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect()).collect();
    let declared = std::mem::take(&mut *REPLACEMENT_TALLY.lock().unwrap_or_else(|e| e.into_inner()));
    let per = |i: usize| c[i] as f64 / frames;
    let tier = RT_TIER.load(Ordering::Relaxed);
    let Some(ready) = peek_rt_state() else {
        tracing::debug!(
            "  host ray tracing: not running (builder hooked {}, tier {}.{}); prebuilds answered by the console \
             library per frame {:.2}",
            crate::raytracing::bvh::is_builder_patched(),
            tier / 10,
            tier % 10,
            per(EV_PREBUILD_CONSOLE),
        );
        return;
    };
    let (other_inputs, moved) = update_inputs::taken();
    let totals = if build_overlap::enabled() {
        let overlaps = OVERLAP_BARRIERS.swap(0, Ordering::Relaxed);
        format!(
            "; interval totals: build overlap barriers {overlaps}, updates rejected by signature {other_inputs}"
        )
    } else {
        String::new()
    };
    tracing::debug!(
        "  host ray tracing, per frame: updates whose host inputs differ from their structure's, made full builds \
         {:.2}; updates and copies dropped for a structure that changed between planning and recording {:.2}; bottom \
         levels larger than the title's range, built in a slab range {:.2}{totals}",
        other_inputs as f64 / frames,
        moved as f64 / frames,
        slab_backing::taken() as f64 / frames,
    );
    let (positions, indices, zeroed) = safe_inputs::taken();
    tracing::debug!(
        "  host ray tracing, per frame: checked copies of float positions {:.2}, of indices {:.2}; transforms set \
         to zero {:.2} (checked inputs {})",
        positions as f64 / frames,
        indices as f64 / frames,
        zeroed as f64 / frames,
        if safe_inputs::on() { "on" } else { "off" },
    );
    let (alive, bytes, tops) = lock_records().as_ref().map_or((0, 0, 0), |m| {
        (m.len(), m.values().map(|s| s.size).sum::<u64>(), m.values().filter(|s| s.top).count())
    });
    let refused: Vec<String> = SkipReason::ALL
        .iter()
        .enumerate()
        .filter(|(i, _)| c[EV_REFUSED + i] > 0)
        .map(|(i, r)| format!("{} {:.2}", r.name(), per(EV_REFUSED + i)))
        .collect();
    let now: Vec<u32> = if ready.counts_data == 0 {
        vec![0; COUNTER_BUFFER_DWORDS as usize]
    } else {
        unsafe { std::slice::from_raw_parts(ready.counts_data as *const u32, COUNTER_BUFFER_DWORDS as usize).to_vec() }
    };
    let mut last = PREVIOUS_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    if last.len() != now.len() {
        *last = vec![0; now.len()];
    }
    let delta: Vec<u32> = now.iter().zip(last.iter()).map(|(n, l)| n.wrapping_sub(*l)).collect();
    *last = now;
    let misses = delta[kelvaroq_shader::emit::sites::RT_COUNTS as usize];
    let leaves: Vec<u64> = LEAF_FLAG_TALLY[0].iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let all: Vec<u64> = LEAF_FLAG_TALLY[1].iter().map(|v| v.load(Ordering::Relaxed)).collect();
    let lp = |k: usize| format!("{:.1} ({})", leaves[k] as f64 / frames, all[k]);
    tracing::debug!(
        "  host ray tracing (tier {}.{}), per frame: builds {:.2}, updates {:.2}, top-level builds \
         {:.2} (the table of the bottom levels made again {:.2} times), rehydrates {:.2}, copies {:.2}, rehydrates in the range of the structure they replace {:.2}, packed index buffers decoded {:.2}, quantised \
         (format 16) geometries decoded {:.2} with {:.0} vertices; updates without a structure (full builds) {:.2}, \
         copies without a source {:.2}; refused: {}; instances naming no host structure {:.1}; structures alive \
         {alive} ({tops} top levels), {:.1} MB; the layer's scratch (rehydrates) at most {:.1} MB a call; frees {:.2} of a structure, {:.2} \
         of other memory; no buffer {:.2}, not one of our lists {:.2}; rehydrated leaves' opaque bit against \
         their geometry's flag, per frame (since the start): structures read {}, leaves {}, opaque {}, differing \
         {} of which leaf opaque and geometry not {} and geometry opaque and leaf not {}, naming no geometry {}; \
         structures not read: unreadable {}, in a buffer the card owns {}",
        tier / 10,
        tier % 10,
        per(EV_BUILDS),
        per(EV_UPDATES),
        per(EV_TOPS),
        SNAPSHOTS_BUILT.swap(0, Ordering::Relaxed) as f64 / frames,
        per(EV_REHYDRATES),
        per(EV_COPIES),
        per(EV_IN_PLACE),
        per(EV_DECODED),
        per(EV_POSITIONS),
        per(EV_POSITION_VERTICES),
        per(EV_UPDATE_WITHOUT),
        per(EV_COPY_WITHOUT),
        if refused.is_empty() { "none".to_owned() } else { refused.join(", ") },
        f64::from(misses) / frames,
        bytes as f64 / (1 << 20) as f64,
        PEAK_REHYDRATE_SCRATCH.load(Ordering::Relaxed) as f64 / (1 << 20) as f64,
        per(EV_FREED),
        per(EV_FREED_OTHER),
        per(EV_NO_MEMORY),
        per(EV_NO_LIST),
        lp(LF_STRUCTURES),
        lp(LF_LEAVES),
        lp(LF_OPAQUE),
        format!(
            "{:.1} ({})",
            (leaves[LF_LEAF_ONLY] + leaves[LF_GEOMETRY_ONLY]) as f64 / frames,
            all[LF_LEAF_ONLY] + all[LF_GEOMETRY_ONLY]
        ),
        lp(LF_LEAF_ONLY),
        lp(LF_GEOMETRY_ONLY),
        lp(LF_NO_GEOMETRY),
        lp(LF_UNREADABLE),
        lp(LF_TAKEN),
    );
    {
        let (leases, leased, slabs, slab_bytes, own) = tally_slabs();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, prebuilt structures (rehydrated, ended with their memory): ranges held {leases} ({:.1} MB) \
             in {slabs} buffers of the layer's ({:.1} MB; of them {own} of one structure); per frame: buffers made \
             {:.2}, released {:.2}; structures ended with their memory {:.2} (of them in no such buffer {:.2}); \
             rehydrates at an address where a structure stands {:.2}; instances of top-level builds naming a \
             structure ended with its memory {:.2} (must be 0)",
            mb(leased),
            mb(slab_bytes),
            per(EV_SLABS_MADE),
            per(EV_SLABS_RELEASED),
            per(EV_ENDED_WITH_MEMORY),
            per(EV_ENDED_UNLEASED),
            per(EV_REHYDRATE_OVER),
            per(EV_NAMED_ENDED),
        );
    }
    {
        let t: [u64; 3] = std::array::from_fn(|i| TRANSFORM_TALLY[i].swap(0, Ordering::Relaxed));
        let check = format!(
            "checked at the list's submission: the same as at the call {:.1}, changed since the call {:.1} (must be \
             0), not readable {:.1}",
            t[TR_SAME] as f64 / frames,
            t[TR_CHANGED] as f64 / frames,
            t[TR_UNREADABLE] as f64 / frames
        );
        tracing::debug!(
            "  host ray tracing, geometry transforms per frame: {:.1} put in the lists' upload memory as the title's \
             bytes at its build and rehydrate calls ({:.1} KB); {check}",
            per(EV_TRANSFORMS),
            per(EV_TRANSFORMS) * 48.0 / 1024.0,
        );
    }
    let [host_slots, empty_slots, retired, run, unready, dispatches, none_shown] = tally_heap_slots();
    tracing::debug!(
        "  host ray tracing: structures in view-heap slots (since the start): slots showing a host top level \
         {host_slots}, the empty one {empty_slots}; made while the host side was not ready {unready}; remakes after \
         a build retired {retired}, run {run}; dispatches of programs that pick structures from the heap \
         {dispatches}, with no slot showing one {none_shown}"
    );
    {
        let mut unbuilt = std::mem::take(&mut *STRAY_WALK_TALLY.lock().unwrap_or_else(|e| e.into_inner()));
        unbuilt.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let walks = {
            let text: Vec<String> = unbuilt.iter().map(|u| format!("{} {:.2}", u.0, u.1 as f64 / frames)).collect();
            if text.is_empty() { "none".to_owned() } else { text.join(", ") }
        };
        let mb = |i: usize| c[i] as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, the title's calls per frame: builds {:.2}, rehydrates {:.2}, copies {:.2}; \
             compaction copies {:.2} \
             ({:.2} MB compacted to {:.2} MB over these frames), compaction copies made as clones: source without \
             ALLOW_COMPACTION {:.2}, its compacted size not read back yet {:.2}; updates of a structure whose update \
             before left another compacted size than its build's {:.2} (taken to be 0); copies of another mode {:.2}; the \
             title's asks for a compacted size {:.2}, given (copied into its readback) {:.2}, not given: structure \
             without ALLOW_COMPACTION {:.2}, no post-build buffer {:.2}, destination with no copy the title reads \
             {:.2}, the rest (no host structure built) {:.2}; asks of another type {:.2}; dispatches of programs \
             that walk the console's structures, which nothing builds ({}): {}",
            per(EV_CALL_BUILDS),
            per(EV_CALL_REHYDRATES),
            per(EV_CALL_COPIES),
            per(EV_COMPACTED),
            mb(EV_COMPACTED_FROM),
            mb(EV_COMPACTED_TO),
            per(EV_COMPACT_UNFLAGGED),
            per(EV_COMPACT_UNREAD),
            per(EV_UPDATE_RESIZED),
            per(EV_COPY_OTHER_MODE),
            per(EV_POST_ASKED),
            per(EV_POST_GIVEN),
            per(EV_POST_UNFLAGGED),
            per(EV_POST_NO_BUFFER),
            per(EV_POST_NO_COPY),
            c[EV_POST_ASKED]
                .saturating_sub(c[EV_POST_GIVEN] + c[EV_POST_UNFLAGGED] + c[EV_POST_NO_BUFFER] + c[EV_POST_NO_COPY])
                as f64
                / frames,
            per(EV_POST_OTHER_TYPE),
            if unbuilt::walk_dropped(false, queries(), unbuilt::on()) {
                "dropped"
            } else {
                "run"
            },
            walks,
        );
    }
    {
        let zero: Vec<String> = SkipReason::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| c[EV_PREBUILD_ZERO + i] > 0)
            .map(|(i, r)| format!("{} {:.2}", r.name(), per(EV_PREBUILD_ZERO + i)))
            .collect();
        tracing::debug!(
            "  host ray tracing, the title's prebuilds per frame: answered with the host's sizes, bottom levels \
             {:.2}, top levels {:.2}; answered 0 (the title allocates and builds nothing): {}; by the console \
             library {:.2}; with a stream description {:.2}",
            per(EV_PREBUILD_BOTTOM),
            per(EV_PREBUILD_TOP),
            if zero.is_empty() { "none".to_owned() } else { zero.join(", ") },
            per(EV_PREBUILD_CONSOLE),
            per(EV_PREBUILD_STREAM),
        );
    }
    {
        let (arena, arena_bytes, other, other_bytes) = tally_allocations();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        let failed = crate::raytracing::bvh::read_alloc_failures();
        let failed_delta = failed.map(|n| n.saturating_sub(PREVIOUS_ALLOC_FAILURES.swap(n, Ordering::Relaxed)));
        tracing::debug!(
            "  host ray tracing, the title's structure memory (host buffers named by their card address): blocks \
             alive, the arena's {arena} ({:.1} MB), the others' (top levels, cube, quad) {other} ({:.1} MB); per \
             frame: blocks made {:.2}, released {:.2}, made by the title's function for want of a buffer {:.2}; \
             builds and copies refused: the host's size larger than the range the title gave {:.2} (must be 0), at an \
             address in no range the title handed out {:.2}; frees of an address neither a range of the arena nor \
             a block {:.2}; structure buffers kept aside for meeting streamed memory's range {:.2}, met it when it \
             was reserved {} (must be 0); the title's failed allocations {}; builds refused for their scratch in \
             the title's buffer: none named {:.2}, not memory the card owns {:.2}, smaller than the host's need \
             {:.2}, a host address not on 256 bytes {:.2} (all must be 0)",
            mb(arena_bytes),
            mb(other_bytes),
            per(EV_BLOCKS_MADE),
            per(EV_BLOCKS_RELEASED),
            per(EV_BLOCKS_TITLE),
            per(EV_LARGER),
            per(EV_UNPLACED),
            per(EV_FREED_NEITHER),
            per(EV_ASIDE),
            OVERLAPS_AT_OPEN.load(Ordering::Relaxed),
            match (failed, failed_delta) {
                (Some(n), Some(d)) => format!("{:.2} per frame ({n} since the start)", d as f64 / frames),
                _ => "not known for this build".to_owned(),
            },
            per(EV_SCRATCH_NONE),
            per(EV_SCRATCH_NOT_OWNED),
            per(EV_SCRATCH_SHORT),
            per(EV_SCRATCH_UNALIGNED),
        );
    }
    for (class, what) in [(Class::Positions, "the positions' pool"), (Class::Structures, "blocks of the title's structure memory")] {
        let n = crate::memory::sparse::counts(class);
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, {what} as reserved buffers mapped where they are used (tiled resources tier {}): \
             reserved buffers alive {} ({:.1} MB reserved, {:.1} MB with memory, {} chunks mapped); per frame: \
             chunks mapped {:.2}, unmapped {:.2}; since the start: spans refused for want of heap memory {} (must \
             be 0), buffers made whole in place of reserved ones {}",
            n.tier,
            n.buffers,
            mb(n.reserved),
            mb(n.held),
            n.mapped,
            n.maps as f64 / frames,
            n.unmaps as f64 / frames,
            n.refused,
            n.whole,
        );
    }
    report_positions(frames, &delta);
    {
        let mut m = OPACITY_MISMATCHES.lock().unwrap_or_else(|e| e.into_inner());
        let said = m.1;
        if m.0.len() > said {
            tracing::debug!(
                "  host ray tracing, rehydrated structures whose leaves' opaque bit differs from their geometry's \
                 flag (the first {MISMATCHED_KEPT}):\n{}",
                m.0[said..].join("\n")
            );
            m.1 = m.0.len();
        }
    }
    let mut programs = Vec::new();
    let mut examples: Vec<String> = Vec::new();
    for (k, n) in pc.iter().enumerate() {
        let Some(hash) = kelvaroq_shader::emit::sites::program_hash(k) else { break };
        let mut sites = Vec::new();
        for s in 0..kelvaroq_shader::emit::sites::sites_listed() {
            let Some((h, site, of, entry)) = kelvaroq_shader::emit::sites::counter_site(s) else { break };
            if h != hash {
                continue;
            }
            let label = format!("site {} of {of} (E {entry:#x})", site + 1);
            let cell = |i: usize| delta.get(4 * s + i).copied().unwrap_or(0);
            if !kelvaroq_shader::emit::sites::has_body(s) {
                continue;
            }
            let view = kelvaroq_shader::emit::sites::view_slot(s as u32).unwrap_or(0) as usize;
            let lanes = cell(0);
            if lanes == 0 {
                continue;
            }
            let per = |i: usize| f64::from(cell(i)) / f64::from(lanes);
            sites.push(format!(
                "{label} (candidate body): {lanes} lanes traced, {} candidates ({:.2} per lane), {} commits ({:.2} per lane), committed hits {:.2}%",
                cell(1),
                per(1),
                cell(2),
                per(2),
                100.0 * per(3)
            ));
            examples.extend(describe_samples(ready.counts_data as *mut u32, k, hash, s, view, &label));
        }
        if n.iter().all(|&v| v == 0) && sites.is_empty() {
            continue;
        }
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash:016x}: structure views bound to a host top level {:.2}, to the empty one {:.2}, dispatches \
             dropped before the host side was ready {:.2}, dropped over a top level not built yet {:.2}, bound \
             with its walks {:.2}; sites with a candidate body (lanes over these frames): {}",
            per(PG_BOUND_HOST),
            per(PG_BOUND_EMPTY),
            per(PG_DROPPED),
            per(PG_DROPPED_UNBUILT),
            per(PG_WALKS_BOUND),
            if sites.is_empty() { "none".to_owned() } else { sites.join("; ") }
        ));
    }
    for (hash, n) in &declared {
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash}: (a replacement with declared structure views) structure views bound to a host top level \
             {:.2}, to the empty one {:.2}, dispatches dropped before the host side was ready {:.2}, dropped \
             over a top level not built yet {:.2}",
            per(PG_BOUND_HOST),
            per(PG_BOUND_EMPTY),
            per(PG_DROPPED),
            per(PG_DROPPED_UNBUILT),
        ));
    }
    tracing::debug!(
        "  host ray tracing, query programs per frame: {}",
        if programs.is_empty() { "none".to_owned() } else { programs.join(" | ") }
    );
    if !examples.is_empty() {
        tracing::debug!("  host ray tracing, committed hits' samples (lanes since the last report):\n{}", examples.join("\n"));
    }
}
