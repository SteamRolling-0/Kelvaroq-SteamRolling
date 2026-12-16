// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::device::object::{self, DESCRIPTOR_HEAP, E_INVALIDARG, HRESULT, Iid, Object, Table, This, guid};
use crate::textures::resource::{Memory, PAGEABLE_IIDS};

mod dynamic_slots;
mod slot_waits;
pub(crate) mod host;
pub(crate) mod hygiene;
pub(crate) mod mesh_slot;
pub(crate) mod stage;

pub fn translate_as_host(null_slot: u32) {
    crate::pipeline::translator::set_view_heap_limit(null_slot);
    crate::pipeline::translator::set_view_title_limit(host::title_end(null_slot.saturating_add(1)));
}

const HEAP_IIDS: [Iid; 4] = [
    guid(
        0x8efb471d,
        0x616c,
        0x4f49,
        [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapDesc {
    kind: u32,
    count: u32,
    flags: u32,
    nodes: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Placement {
    address: u64,
    size: u64,
}

#[repr(C)]
pub(crate) struct Heap {
    object: Object,
    desc: HeapDesc,
    pub(crate) start: u64,
    memory: Option<Memory>,
    host: std::sync::OnceLock<Option<host::HostHeap>>,
    pending: std::sync::Mutex<Vec<u32>>,
}

pub(crate) fn heap<'a>(this: This) -> &'a Heap {
    unsafe { &*this.cast::<Heap>() }
}

impl Heap {
    pub(crate) fn samplers(&self) -> bool {
        self.desc.kind == SAMPLERS
    }

    pub(crate) fn host(&self) -> Option<&host::HostHeap> {
        if let Some(h) = self.host.get() {
            return h.as_ref();
        }
        if self.desc.flags & SHADER_VISIBLE == 0 || !matches!(self.desc.kind, VIEWS_KIND | SAMPLERS)
        {
            return None;
        }
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        self.host
            .get_or_init(|| {
                let step = u64::from(increment(self.desc.kind)?);
                let h = host::HostHeap::new(self.samplers(), self.desc.count)?;
                for i in pending.drain(..) {
                    h.mirror(i, self.start + u64::from(i) * step, false);
                }
                Some(h)
            })
            .as_ref()
    }

    pub(crate) fn handle(&self, index: u32) -> Option<u64> {
        let step = u64::from(increment(self.desc.kind)?);
        (index < self.desc.count).then(|| self.start + u64::from(index) * step)
    }

    pub(crate) fn index(&self, handle: u64) -> Option<u32> {
        let step = u64::from(increment(self.desc.kind)?);
        let at = handle.checked_sub(self.start)?;
        let index = at / step;
        (index < u64::from(self.desc.count)).then_some(index as u32)
    }

    pub(crate) fn end(&self) -> u64 {
        increment(self.desc.kind).map_or(self.start, |step| self.start + u64::from(step) * u64::from(self.desc.count))
    }
}

const VIEWS_KIND: u32 = 0;
const SAMPLERS: u32 = 1;
const SHADER_VISIBLE: u32 = 1;

static SHADER_HEAPS: std::sync::RwLock<Vec<(u64, u64, usize)>> = std::sync::RwLock::new(Vec::new());

static SHADER_HEAPS_READ: std::sync::atomic::AtomicPtr<Vec<(u64, u64, usize)>> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

fn shader_heaps_change(f: impl FnOnce(&mut Vec<(u64, u64, usize)>)) {
    let mut heaps = SHADER_HEAPS.write().unwrap_or_else(|e| e.into_inner());
    f(&mut heaps);
    let read = Box::leak(Box::new(heaps.clone()));
    let bytes = (size_of::<Vec<(u64, u64, usize)>>() + read.capacity() * size_of::<(u64, u64, usize)>()) as u64;
    HEAP_LISTS_KEPT[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    HEAP_LISTS_KEPT[1].fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
    SHADER_HEAPS_READ.store(read, std::sync::atomic::Ordering::Release);
}

static HEAP_LISTS_KEPT: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

static HEAP_CACHES_PURGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn host_heap_gone(key: usize) {
    let purged = u64::from(crate::memory::by_address::heap_gone(key)) + u64::from(crate::submission::draw::heap_gone(key));
    HEAP_CACHES_PURGED.fetch_add(purged, std::sync::atomic::Ordering::Relaxed);
}

fn shader_slot<'a>(handle: u64) -> Option<(&'a Heap, u32)> {
    let heaps = unsafe { SHADER_HEAPS_READ.load(std::sync::atomic::Ordering::Acquire).as_ref() }?;
    let &(_, _, at) = heaps
        .iter()
        .find(|&&(start, end, _)| (start..end).contains(&handle))?;
    let heap = unsafe { &*(at as *const Heap) };
    Some((heap, heap.index(handle)?))
}

fn mirror(handle: u64, by: host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            host.mirror_by(index, handle, by);
        }
        return;
    }
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => pending.push(index),
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                host.mirror_by(index, handle, by);
            }
        }
    }
}

pub(crate) fn mirror_now(handle: u64) {
    mirror(handle, host::By::Drain);
}

pub fn view_slot_freeing(handle: u64) {
    crate::textures::events::slot_freed(handle);
}

pub fn view_slot_freed(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        host.buffer_slot_freed(index);
    }
}

pub(crate) fn view_slot_returning(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
        && (host.returned(index) || host.keeps(index))
    {
        mirror_now(handle);
    }
}

pub(crate) fn remake(handle: u64, by: host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    if let Some(Some(host)) = heap.host.get() {
        host.remake(index, handle, by);
    }
}

pub(crate) fn remake_samplers() -> u32 {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    let Some(step) = increment(SAMPLERS) else {
        return 0;
    };
    let mut remade = 0;
    for &(start, _, at) in heaps.iter() {
        let heap = unsafe { &*(at as *const Heap) };
        if !heap.samplers() {
            continue;
        }
        let Some(Some(host)) = heap.host.get() else {
            continue;
        };
        for index in 0..heap.desc.count {
            let handle = start + u64::from(index) * u64::from(step);
            if matches!(
                view(handle),
                Some(View::Sampler(_) | View::ConsoleSampler(_))
            ) {
                host.remake(index, handle, host::By::Drain);
                remade += 1;
            }
        }
    }
    remade
}

pub(crate) fn structure_view_at(handle: u64) -> Option<u64> {
    shader_slot(handle)?;
    view(handle).as_ref().and_then(structure_address)
}

pub(crate) fn structure_address(view: &View) -> Option<u64> {
    match view {
        View::Shader(_, Some(d)) if d[1] == 11 => Some(u64::from(d[4]) | u64::from(d[5]) << 32),
        _ => None,
    }
}

pub(crate) fn unmake_shown(handle: u64, texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource) -> bool {
    let Some((heap, index)) = shader_slot(handle) else {
        return false;
    };
    match heap.host.get() {
        Some(Some(host)) => host.unmake_shown(index, handle, texture),
        _ => false,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DynamicRun {
    heap: usize,
    serial: u64,
    first: u32,
    n: u32,
}

impl DynamicRun {
    pub(crate) fn new(heap: usize, host: &host::HostHeap, first: u32, n: u32) -> Self {
        Self {
            heap,
            serial: host.serial(),
            first,
            n,
        }
    }
}

pub(crate) fn release_dynamic(run: DynamicRun) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    if heaps.iter().any(|&(_, _, h)| h == run.heap)
        && let Some(Some(host)) = unsafe { &*(run.heap as *const Heap) }.host.get()
    {
        host.release(run.serial, run.first, run.n);
    }
}

impl Drop for Heap {
    fn drop(&mut self) {
        let at = std::ptr::from_ref::<Heap>(self) as usize;
        shader_heaps_change(|heaps| heaps.retain(|&(_, _, h)| h != at));
        if let Some(Some(host)) = self.host.get() {
            host_heap_gone(std::ptr::from_ref(host) as usize);
        }
    }
}

fn increment(kind: u32) -> Option<u32> {
    [32, 16, 128, 128].get(kind as usize).copied()
}

pub(crate) extern "system" fn increment_size(_: This, kind: u32) -> u32 {
    increment(kind).unwrap_or(0)
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RtvRecord {
    tag: u32,
    described: u32,
    pub(crate) resource: This,
    desc: [u32; 6],
}
unsafe impl Send for RtvRecord {}
const RTV_TAG: u32 = u32::from_le_bytes(*b"vRTV");
const _: () = assert!(size_of::<RtvRecord>() <= 112);

impl RtvRecord {
    pub(crate) fn desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RENDER_TARGET_VIEW_DESC> {
        const TEXTURE_2D: u32 = 4;
        self.host_desc(TEXTURE_2D)
    }

    pub(crate) fn depth_desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_STENCIL_VIEW_DESC> {
        const TEXTURE_2D: u32 = 3;
        self.host_desc(TEXTURE_2D)
    }

    fn host_desc<T>(&self, dimension: u32) -> Option<T> {
        assert!(size_of::<T>() <= size_of::<[u32; 6]>());
        let mut words = if self.described != 0 {
            self.desc
        } else {
            [
                crate::textures::resource::view_format(self.resource)?,
                dimension,
                0,
                0,
                0,
                0,
            ]
        };
        words[0] = crate::textures::resource::target_format(crate::textures::resource::pc_format(words[0]));
        Some(unsafe { (&raw const words).cast::<T>().read_unaligned() })
    }
}

pub(crate) extern "system" fn create_rtv(
    _: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    if handle == 0 {
        return;
    }
    let described = unsafe { desc.as_ref() };
    let record = RtvRecord {
        tag: RTV_TAG,
        described: u32::from(described.is_some()),
        resource,
        desc: described.copied().unwrap_or_default(),
    };
    unsafe { (handle as *mut RtvRecord).write_unaligned(record) };
}

pub(crate) extern "system" fn create_dsv(
    this: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    create_rtv(this, resource, desc, handle);
    if handle != 0 {
        unsafe { (handle as *mut u32).write_unaligned(DSV_TAG) };
    }
}
const DSV_TAG: u32 = u32::from_le_bytes(*b"vDSV");

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum View {
    Constant(u64, u32),
    Shader(usize, Option<[u32; 10]>),
    Unordered(usize, usize, Option<[u32; 10]>),
    Sampler([u32; 13]),
    ConsoleSampler([u32; 27]),
    Placed(bool, [u32; 14], [u32; 16]),
}

impl View {
    pub(crate) fn is_buffer(&self) -> bool {
        const BUFFER: u32 = 1;
        match self {
            View::Placed(unordered, resource, _) => *unordered || resource[0] == BUFFER,
            View::Constant(..) => true,
            View::Shader(r, _) | View::Unordered(r, _, _) => {
                crate::textures::resource::buffer_bytes(*r as This).is_some()
            }
            View::Sampler(_) | View::ConsoleSampler(_) => false,
        }
    }
}

struct Views {
    list: Vec<(View, u32)>,
    index: std::collections::BTreeMap<View, u32>,
    by_resource: std::collections::BTreeMap<usize, Vec<u32>>,
    free: Vec<u32>,
    shapes: usize,
    read: Vec<u32>,
    ownerless: hygiene::Ownerless,
    kinds: [u64; ENTRY_KINDS],
    going: Vec<u32>,
}

const EMPTY_VIEWS: Views = Views {
    list: Vec::new(),
    index: std::collections::BTreeMap::new(),
    by_resource: std::collections::BTreeMap::new(),
    free: Vec::new(),
    shapes: 0,
    read: Vec::new(),
    ownerless: hygiene::Ownerless::new(),
    kinds: [0; ENTRY_KINDS],
    going: Vec::new(),
};

static VIEWS: std::sync::Mutex<Views> = std::sync::Mutex::new(EMPTY_VIEWS);

const ENTRY_KINDS: usize = 5;
const OF_RESOURCES: usize = 0;
const OF_PLACED: usize = 1;
const OF_CONSTANTS: usize = 2;
const OF_SAMPLERS: usize = 3;
const OF_NOTHING: usize = 4;

fn entry_kind(view: &View) -> usize {
    match view {
        View::Shader(0, _) | View::Unordered(0, ..) => OF_NOTHING,
        View::Shader(..) | View::Unordered(..) => OF_RESOURCES,
        View::Placed(..) => OF_PLACED,
        View::Constant(..) => OF_CONSTANTS,
        View::Sampler(_) | View::ConsoleSampler(_) => OF_SAMPLERS,
    }
}

fn ownerless_kind(kind: usize) -> bool {
    kind == OF_PLACED || kind == OF_CONSTANTS
}

fn strict_clock() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_VIEW_CLOCK").is_ok_and(|v| v.trim() == "1"))
}

fn age_out_cap() -> Option<usize> {
    static CAP: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        let default = if strict_clock() { hygiene::CLOCK_CAP } else { hygiene::CAP };
        let cap = match std::env::var("KELVAROQ_VIEW_AGE_OUT").as_deref().map(str::trim) {
            Ok("0") => None,
            Ok(n) => Some(n.parse::<usize>().ok().filter(|&n| n > 1).map_or(default, |n| n.max(hygiene::CAP_LEAST))),
            Err(_) => Some(default),
        };
        match cap {
            Some(cap) if strict_clock() => tracing::info!(cap, "view table: strict second chance for ownerless entries"),
            Some(cap) => tracing::info!(
                cap,
                age_frames = hygiene::AGE_FRAMES,
                "view table: past the cap, the entries of no resource object (views of placed memory past the last \
                 shape, constant views that fit no record) are let go, the least recently read first, none read in the \
                 last frames named (KELVAROQ_VIEW_AGE_OUT)"
            ),
            None => tracing::info!("view table: the entries of no resource object are kept for the run (KELVAROQ_VIEW_AGE_OUT=0)"),
        }
        cap
    })
}

fn filler_cleared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_VIEW_FILLER").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "placed views: {} (KELVAROQ_VIEW_FILLER)",
            if on {
                "the words D3D12 does not read (padding, the union's tail, the console's words) cleared: views that \
                 differ only there are one shape"
            } else {
                "the title's words kept whole"
            }
        );
        on
    })
}

static FILLER: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
const FILLER_TOGETHER: u32 = 1 << 10;

thread_local! {
    static FILLER_HERE: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0; 2]) };
}

pub(crate) fn placed_read(unordered: bool, resource: [u32; 14], desc: [u32; 16]) -> ([u32; 14], [u32; 16]) {
    if !filler_cleared() {
        return (resource, desc);
    }
    let read = hygiene::read_words(unordered, &resource, &desc);
    let held = read != (resource, desc);
    FILLER_HERE.with(|c| {
        let [seen, filler] = c.get();
        let (seen, filler) = (seen + 1, filler + u32::from(held));
        if seen == FILLER_TOGETHER {
            FILLER[0].fetch_add(u64::from(seen), std::sync::atomic::Ordering::Relaxed);
            FILLER[1].fetch_add(u64::from(filler), std::sync::atomic::Ordering::Relaxed);
            c.set([0; 2]);
        } else {
            c.set([seen, filler]);
        }
    });
    read
}

fn use_frame() -> u64 {
    crate::submission::frame::current() + 1
}
const VIEW_TAG: u32 = u32::from_le_bytes(*b"vVIE");

const KIND_SHIFT: u32 = 30;
const GENERATIONS: u32 = (1 << KIND_SHIFT) - 1;
const CONSTANT: u32 = 1;
const PLACED: u32 = 2;
const MIP: u32 = 3;
const CONSTANT_ADDRESS_BITS: u32 = 47;
const PLACED_ADDRESS_BITS: u32 = 40;
const SHAPES: usize = 1 << (62 - PLACED_ADDRESS_BITS);

type Shape = (bool, [u32; 14], [u32; 14]);

static SHAPE_PAGES: [std::sync::OnceLock<Box<[std::sync::OnceLock<Shape>]>>; SHAPES / SHAPE_PAGE] =
    [const { std::sync::OnceLock::new() }; SHAPES / SHAPE_PAGE];
const SHAPE_PAGE: usize = 1 << 10;

fn shape_at(n: usize) -> Option<&'static Shape> {
    SHAPE_PAGES.get(n / SHAPE_PAGE)?.get()?.get(n % SHAPE_PAGE)?.get()
}

static SHAPE_INDEX: [std::sync::atomic::AtomicU32; SHAPES * 2] =
    [const { std::sync::atomic::AtomicU32::new(0) }; SHAPES * 2];

fn shape_hash(shape: &Shape) -> u64 {
    let mut h = u64::from(shape.0);
    for &word in shape.1.iter().chain(&shape.2) {
        h = (h ^ u64::from(word)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    }
    h
}

fn shape_indexed(shape: &Shape, h: u64) -> Result<u32, usize> {
    const _: () = assert!((SHAPES * 2).is_power_of_two());
    let mut at = (h >> (64 - (SHAPES * 2).trailing_zeros())) as usize;
    loop {
        match SHAPE_INDEX[at].load(std::sync::atomic::Ordering::Acquire) {
            0 => return Err(at),
            n if shape_at(n as usize - 1) == Some(shape) => return Ok(n - 1),
            _ => at = (at + 1) % (SHAPES * 2),
        }
    }
}

const SHAPE_NUMBERS_KEPT: usize = 1 << 12;

#[cfg(feature = "diagnostics")]
static SHAPES_NUMBERED: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

#[cfg(feature = "diagnostics")]
pub(crate) fn shapes_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let [own, indexed, locked] = [0, 1, 2].map(|i| SHAPES_NUMBERED[i].swap(0, Relaxed) as f64 / frames);
    tracing::debug!(
        "  placed views' shapes numbered per frame: {own:.0} from the thread's own list, {indexed:.0} from the index, \
         {locked:.1} under the views' lock"
    );
}

thread_local! {
    static SHAPE_NUMBERS: std::cell::RefCell<Vec<Option<(Shape, u32)>>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn shape_number(shape: Shape) -> Option<u32> {
    #[cfg(feature = "diagnostics")]
    let had = |by: usize| SHAPES_NUMBERED[by].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let h = shape_hash(&shape);
    let at = h as usize % SHAPE_NUMBERS_KEPT;
    let known = SHAPE_NUMBERS.with_borrow(|kept| match kept.get(at) {
        Some(Some((s, n))) if *s == shape => Some(*n),
        _ => None,
    });
    if known.is_some() {
        #[cfg(feature = "diagnostics")]
        had(0);
        return known;
    }
    let n = match shape_indexed(&shape, h) {
        Ok(n) => {
            #[cfg(feature = "diagnostics")]
            had(1);
            n
        }
        Err(_) => {
            #[cfg(feature = "diagnostics")]
            had(2);
            VIEWS.lock().unwrap_or_else(|e| e.into_inner()).shape(shape, h)?
        }
    };
    SHAPE_NUMBERS.with_borrow_mut(|kept| {
        if kept.is_empty() {
            kept.resize(SHAPE_NUMBERS_KEPT, None);
        }
        kept[at] = Some((shape, n));
    });
    Some(n)
}

#[cfg(feature = "diagnostics")]
static NAMED_WHOLE: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

fn kind_words(kind: u32, payload: u64) -> [u32; 2] {
    [payload as u32, kind << KIND_SHIFT | (payload >> 32) as u32]
}

fn payload(i: u32, generation: u32) -> u64 {
    u64::from(generation & GENERATIONS) << 32 | u64::from(i)
}

fn constant_words(address: u64, size: u32) -> Option<[u32; 2]> {
    if address >> CONSTANT_ADDRESS_BITS != 0 {
        return None;
    }
    let code = if size < 1 << 14 {
        u64::from(size)
    } else if size.is_multiple_of(256) && size >> 8 < 1 << 14 {
        1 << 14 | u64::from(size >> 8)
    } else {
        return None;
    };
    Some(kind_words(CONSTANT, code << CONSTANT_ADDRESS_BITS | address))
}

fn constant_of(i: u32, generation: u32) -> View {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if code >> 14 == 0 { code } else { (code & 0x3fff) << 8 };
    View::Constant(payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size)
}

fn shape_of(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> (Shape, u64) {
    let mut rest = [0u32; 14];
    rest[..10].copy_from_slice(&desc[..10]);
    rest[10..].copy_from_slice(&desc[12..]);
    (
        (unordered, *resource, rest),
        u64::from(desc[10]) | u64::from(desc[11]) << 32,
    )
}

fn placed_words(shape: u32, address: u64) -> [u32; 2] {
    kind_words(PLACED, u64::from(shape) << PLACED_ADDRESS_BITS | address)
}

fn placed_of(i: u32, generation: u32) -> Option<View> {
    let payload = payload(i, generation);
    let bits = payload & ((1 << PLACED_ADDRESS_BITS) - 1);
    let address = if generation >> KIND_SHIFT == MIP { crate::textures::mips::from_record(bits) } else { bits };
    let &(unordered, resource, rest) = shape_at((payload >> PLACED_ADDRESS_BITS) as usize)?;
    let mut desc = [0u32; 16];
    desc[..10].copy_from_slice(&rest[..10]);
    (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
    desc[12..].copy_from_slice(&rest[10..]);
    Some(View::Placed(unordered, resource, desc))
}

fn mip_words(shape: u32, handle: u64) -> [u32; 2] {
    const _: () = assert!(crate::textures::mips::RECORD_BITS == PLACED_ADDRESS_BITS);
    kind_words(MIP, u64::from(shape) << PLACED_ADDRESS_BITS | crate::textures::mips::to_record(handle))
}

impl Views {
    fn shape(&mut self, shape: Shape, h: u64) -> Option<u32> {
        let place = match shape_indexed(&shape, h) {
            Ok(n) => return Some(n),
            Err(place) => place,
        };
        if self.shapes >= SHAPES {
            return None;
        }
        let at = self.shapes;
        let page = SHAPE_PAGES[at / SHAPE_PAGE].get_or_init(|| (0..SHAPE_PAGE).map(|_| std::sync::OnceLock::new()).collect());
        let _ = page[at % SHAPE_PAGE].set(shape);
        self.shapes += 1;
        SHAPE_INDEX[place].store(at as u32 + 1, std::sync::atomic::Ordering::Release);
        Some(at as u32)
    }

    fn entry(&mut self, view: View) -> [u32; 2] {
        let mut ended = None;
        let policy = || age_out_cap().map(|cap| (cap, strict_clock()));
        self.entry_at(
            view,
            use_frame(),
            policy,
            stage::last_use,
            |i, generation| {
                let log =
                    ended.get_or_insert_with(|| ENDED.lock().unwrap_or_else(|e| e.into_inner()));
                note_ended(log, i);
                stage::forgot(i, generation);
            },
        )
    }

    fn entry_at(
        &mut self,
        view: View,
        now: u64,
        policy: impl FnOnce() -> Option<(usize, bool)>,
        staged: impl Fn(u32) -> u64,
        ended: impl FnMut(u32, u32),
    ) -> [u32; 2] {
        let kind = entry_kind(&view);
        if let Some(&i) = self.index.get(&view) {
            if ownerless_kind(kind) {
                self.read[i as usize] = now as u32;
            }
            return [i, self.list[i as usize].1];
        }
        let mut first_read = now as u32;
        if ownerless_kind(kind)
            && let Some((cap, clock)) = policy()
        {
            if clock {
                first_read = 0;
            }
            if self.ownerless.len() >= cap {
                self.make_room(cap, now, clock, staged, ended);
            }
        }
        let i = match self.free.pop() {
            Some(i) => {
                self.list[i as usize].0 = view.clone();
                self.read[i as usize] = first_read;
                i
            }
            None => {
                self.list.push((view.clone(), 1));
                self.read.push(first_read);
                self.list.len() as u32 - 1
            }
        };
        for r in view.resources().into_iter().filter(|&r| r != 0) {
            self.by_resource.entry(r).or_default().push(i);
        }
        self.index.insert(view, i);
        self.kinds[kind] += 1;
        if ownerless_kind(kind) {
            self.ownerless.made(i);
        }
        [i, self.list[i as usize].1]
    }

    fn make_room(
        &mut self,
        cap: usize,
        now: u64,
        clock: bool,
        staged: impl Fn(u32) -> u64,
        mut ended: impl FnMut(u32, u32),
    ) {
        let mut going = std::mem::take(&mut self.going);
        let read = &mut self.read;
        if clock {
            going.extend(self.ownerless.clock(
                cap,
                |j| std::mem::take(&mut read[j as usize]) != 0,
                |j| staged(j) != 0,
            ));
        } else {
            self.ownerless.past_cap(
                cap - 1,
                now,
                hygiene::AGE_FRAMES,
                |j| u64::from(read[j as usize]).max(staged(j)),
                &mut going,
            );
        }
        for &j in &going {
            if let Some(generation) = self.let_go(j) {
                ended(j, generation);
            }
        }
        going.clear();
        self.going = going;
    }

    fn let_go(&mut self, i: u32) -> Option<u32> {
        let (view, generation) = self.list.get(i as usize).cloned()?;
        let kind = entry_kind(&view);
        if !ownerless_kind(kind) || self.index.get(&view) != Some(&i) {
            return None;
        }
        self.index.remove(&view);
        self.list[i as usize].1 = ((generation + 1) & GENERATIONS).max(1);
        self.free.push(i);
        self.kinds[kind] -= 1;
        Some(generation)
    }
}

fn note_ended(ended: &mut std::collections::VecDeque<(u64, u32)>, i: u32) {
    let most = if stage::long_logs() { ENDED_LOG } else { ENDED_LOG_SHORT };
    if ended.len() >= most {
        ended.pop_front();
    }
    ended.push_back((ENDED_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1, i));
}

fn words_for(view: View) -> [u32; 2] {
    match &view {
        View::Constant(address, size) => {
            if let Some(words) = constant_words(*address, *size) {
                #[cfg(feature = "diagnostics")]
                NAMED_WHOLE[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return words;
            }
        }
        View::Placed(unordered, resource, desc) => {
            let (shape, address) = shape_of(*unordered, resource, desc);
            if crate::textures::mips::is_handle(address)
                && let Some(shape) = shape_number(shape)
            {
                return mip_words(shape, address);
            }
            if address >> PLACED_ADDRESS_BITS == 0
                && let Some(shape) = shape_number(shape)
            {
                #[cfg(feature = "diagnostics")]
                NAMED_WHOLE[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return placed_words(shape, address);
            }
        }
        _ => {}
    }
    VIEWS.lock().unwrap_or_else(|e| e.into_inner()).entry(view)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn views_kept() -> [u64; 8] {
    use std::sync::atomic::Ordering::Relaxed;
    let views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let each = size_of::<(View, u32)>() as u64;
    let shape = size_of::<Shape>() as u64;
    let (mut constants, mut placed) = (0, 0);
    for (view, _) in &views.list {
        match view {
            View::Constant(..) => constants += 1,
            View::Placed(..) => placed += 1,
            _ => {}
        }
    }
    [
        views.list.len() as u64,
        views.free.len() as u64,
        views.list.capacity() as u64 * each
            + views.index.len() as u64 * each * 3 / 2
            + views.shapes.next_multiple_of(SHAPE_PAGE) as u64 * shape
            + (views.shapes as u64 * 4096).min(SHAPES as u64 * 8),
        constants,
        placed,
        views.shapes as u64,
        NAMED_WHOLE[0].load(Relaxed),
        NAMED_WHOLE[1].load(Relaxed),
    ]
}

pub(crate) struct ViewCensus {
    pub(crate) entries: u64,
    pub(crate) free: u64,
    pub(crate) by_kind: [u64; ENTRY_KINDS],
    pub(crate) entry_bytes: u64,
    pub(crate) table_bytes: u64,
    pub(crate) ownerless: u64,
    pub(crate) ownerless_most: u64,
    pub(crate) ownerless_made: u64,
    pub(crate) aged: u64,
    pub(crate) spared: u64,
    pub(crate) cap: Option<usize>,
    pub(crate) shapes: u64,
    pub(crate) shapes_most: u64,
    pub(crate) shape_bytes: u64,
    pub(crate) placed_seen: u64,
    pub(crate) placed_filler: u64,
    pub(crate) filler_cleared: bool,
    pub(crate) heap_lists: [u64; 2],
    pub(crate) heap_caches_purged: u64,
}

pub(crate) fn view_census() -> ViewCensus {
    use std::sync::atomic::Ordering::Relaxed;
    let each = size_of::<(View, u32)>() as u64;
    let entry_bytes = each + 4 + (size_of::<View>() as u64 + 4) * 3 / 2;
    let views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let table_bytes = views.list.capacity() as u64 * each
        + views.read.capacity() as u64 * 4
        + views.free.capacity() as u64 * 4
        + views.index.len() as u64 * (size_of::<View>() as u64 + 4) * 3 / 2
        + views.ownerless.bytes();
    let shape = size_of::<std::sync::OnceLock<Shape>>() as u64;
    ViewCensus {
        entries: views.list.len() as u64,
        free: views.free.len() as u64,
        by_kind: views.kinds,
        entry_bytes,
        table_bytes,
        ownerless: views.ownerless.len() as u64,
        ownerless_most: views.ownerless.most as u64,
        ownerless_made: views.ownerless.made,
        aged: views.ownerless.aged,
        spared: views.ownerless.spared,
        cap: age_out_cap(),
        shapes: views.shapes as u64,
        shapes_most: SHAPES as u64,
        shape_bytes: views.shapes.next_multiple_of(SHAPE_PAGE) as u64 * shape
            + (views.shapes as u64 * 4096).min(size_of_val(&SHAPE_INDEX) as u64),
        placed_seen: FILLER[0].load(Relaxed),
        placed_filler: FILLER[1].load(Relaxed),
        filler_cleared: filler_cleared(),
        heap_lists: [HEAP_LISTS_KEPT[0].load(Relaxed), HEAP_LISTS_KEPT[1].load(Relaxed)],
        heap_caches_purged: HEAP_CACHES_PURGED.load(Relaxed),
    }
}

impl View {
    fn resources(&self) -> [usize; 2] {
        match *self {
            View::Shader(r, _) => [r, 0],
            View::Unordered(r, counter, _) => [r, counter],
            _ => [0, 0],
        }
    }

    fn waiting_texture(&self) -> Option<usize> {
        match *self {
            View::Shader(r, _) | View::Unordered(r, _, _)
                if crate::textures::resource::host_waits(r as This) =>
            {
                Some(r)
            }
            _ => None,
        }
    }
}

static WAITING: std::sync::Mutex<std::collections::BTreeMap<usize, Vec<u64>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

static MADE_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

static STATED_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn stated_late(resource: usize) {
    STATED_LATE.lock().unwrap_or_else(|e| e.into_inner()).push(resource);
}

pub(crate) fn waits(resource: usize) -> bool {
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).get(&resource).is_some_and(|slots| !slots.is_empty())
}

#[cfg(feature = "diagnostics")]
pub(crate) static MAKINGS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];
#[cfg(feature = "diagnostics")]
pub(crate) const PLACED_AT_WRITE: usize = 0;
#[cfg(feature = "diagnostics")]
pub(crate) const PLACED_AT_WRITE_NULL: usize = 1;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_AT_WRITE: usize = 2;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_LEFT_BY_DRAIN: usize = 3;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_AT_STATEMENT: usize = 4;

#[cfg(feature = "diagnostics")]
pub(crate) fn makings_line() {
    let [placed, null, write, drain, statement] = MAKINGS.each_ref().map(|c| c.load(std::sync::atomic::Ordering::Relaxed));
    tracing::debug!(
        "texture views made at the title's statements since the start: {placed} slots made at the write of a view \
         placed at an object's memory ({null} of them null: the host made no view); host copies of textures the \
         title fills made because the title had stated them written: {write} at a view's write ({drain} more found \
         by a slot made inside a drain and left to the next submission), {statement} at the statement for slots \
         that waited"
    );
}

pub(crate) fn texture_made(resource: usize) {
    MADE_LATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(resource);
}

fn wait_for(resource: usize, handle: u64) {
    const MOST: usize = 64;
    let many = {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let slots = waiting.entry(resource).or_default();
        if !slots.contains(&handle) {
            slots.push(handle);
        }
        slots.len() > MOST
    };
    if many {
        let _ = crate::textures::resource::host_copy(resource as This);
    } else if !crate::textures::resource::host_waits(resource as This) {
        texture_made(resource);
    }
}

pub(crate) fn make_waiting() {
    let stated = std::mem::take(&mut *STATED_LATE.lock().unwrap_or_else(|e| e.into_inner()));
    for resource in stated {
        crate::textures::resource::host_copy_stated(resource as This);
    }
    let made = std::mem::take(&mut *MADE_LATE.lock().unwrap_or_else(|e| e.into_inner()));
    for resource in made {
        let handles = WAITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&resource);
        for handle in handles.into_iter().flatten() {
            let Some((heap, index)) = shader_slot(handle) else {
                continue;
            };
            let same = match view(handle) {
                Some(View::Shader(r, _) | View::Unordered(r, _, _)) => r == resource,
                _ => false,
            };
            if same && let Some(Some(host)) = heap.host.get() {
                host.mirror(index, handle, true);
            }
        }
    }
}

fn record(handle: u64, view: View) {
    if write_record(handle, view) {
        mirror(handle, host::By::Write);
    }
}

fn write_record(handle: u64, view: View) -> bool {
    if handle == 0 {
        return false;
    }
    let carried = (!matches!(view, View::Sampler(_) | View::ConsoleSampler(_))).then_some([0; 5]);
    let [i, generation] = words_for(view);
    write_words(handle, i, generation, carried);
    true
}

fn write_words(handle: u64, i: u32, generation: u32, carried: Option<[u32; 5]>) {
    let _writing = writing(handle);
    match carried {
        Some([a, b, c, d, e]) => {
            unsafe { (handle as *mut [u32; 8]).write_unaligned([VIEW_TAG, i, generation, a, b, c, d, e]) };
        }
        None => unsafe { (handle as *mut [u32; 3]).write_unaligned([VIEW_TAG, i, generation]) },
    }
}

#[repr(align(128))]
struct Stripe(std::sync::atomic::AtomicU64);
const STRIPES: usize = 4096;
const SPIN_STRIPES: usize = 64;
static STRIPE: [Stripe; STRIPES] = [const { Stripe(std::sync::atomic::AtomicU64::new(0)) }; STRIPES];
const STRIPE_SLEEPER: u64 = 1 << 16;
const STRIPE_WRITERS: u64 = STRIPE_SLEEPER - 1;
const STRIPE_DONE: u64 = STRIPE_SLEEPER << 1;
const READ_YIELD_AT: u32 = 64;
const READ_SLEEP_AT: u32 = 128;
const READ_SLEEP_MS: u32 = 1;

fn record_park() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_RECORD_PARK").map_or(true, |v| v.trim() != "0");
        let how = if on {
            "yields, then sleeps until it ends; 4096 stripes"
        } else {
            "spins; 64 stripes"
        };
        tracing::info!("view records: a reader that meets a write {how} (KELVAROQ_RECORD_PARK)");
        on
    })
}

fn stripe_index(handle: u64, park: bool) -> usize {
    let slot = handle >> 5;
    if !park {
        return slot as usize % SPIN_STRIPES;
    }
    (slot ^ (slot >> 12) ^ (slot >> 24)) as usize % STRIPES
}

fn stripe(handle: u64) -> &'static std::sync::atomic::AtomicU64 {
    &STRIPE[stripe_index(handle, record_park())].0
}

pub(crate) struct Writing(&'static std::sync::atomic::AtomicU64);

impl Drop for Writing {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::Release;
        use windows_sys::Win32::System::Threading::WakeByAddressAll;
        let was = self.0.fetch_add(STRIPE_DONE - 1, Release);
        if was & (STRIPE_SLEEPER | STRIPE_WRITERS) == STRIPE_SLEEPER | 1 {
            self.0.fetch_and(!STRIPE_SLEEPER, Release);
            unsafe { WakeByAddressAll(self.0.as_ptr().cast()) };
        }
    }
}

pub(crate) fn writing(handle: u64) -> Writing {
    write_in(stripe(handle))
}

fn write_in(stripe: &'static std::sync::atomic::AtomicU64) -> Writing {
    use std::sync::atomic::{Ordering, fence};
    stripe.fetch_add(1, Ordering::Relaxed);
    fence(Ordering::Release);
    Writing(stripe)
}

pub(crate) fn read_record<const N: usize>(handle: u64) -> [u32; N] {
    let park = record_park();
    read_in(&STRIPE[stripe_index(handle, park)].0, park, || {
        read_words::<N>(handle)
    })
}

#[inline]
fn read_in<const N: usize>(
    stripe: &std::sync::atomic::AtomicU64,
    park: bool,
    mut read: impl FnMut() -> [u32; N],
) -> [u32; N] {
    use std::sync::atomic::{Ordering, fence};
    #[cfg(feature = "diagnostics")]
    let mut again = false;
    let mut tries = 0u32;
    loop {
        let before = stripe.load(Ordering::Acquire);
        let written = before & STRIPE_WRITERS != 0;
        if !written {
            let words = read();
            fence(Ordering::Acquire);
            if stripe.load(Ordering::Relaxed) == before {
                #[cfg(feature = "diagnostics")]
                if again {
                    RECORDS[READS_RETRIED].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                return words;
            }
        }
        #[cfg(feature = "diagnostics")]
        {
            again = true;
        }
        if !park {
            std::hint::spin_loop();
            continue;
        }
        tries += 1;
        if written && tries >= READ_SLEEP_AT {
            sleep_on(stripe, before);
            tries = 0;
        } else if tries == READ_YIELD_AT {
            std::thread::yield_now();
        } else {
            std::hint::spin_loop();
        }
    }
}

#[cold]
fn sleep_on(stripe: &std::sync::atomic::AtomicU64, seen: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    use windows_sys::Win32::System::Threading::WaitOnAddress;
    let marked = seen | STRIPE_SLEEPER;
    if marked != seen
        && stripe
            .compare_exchange(seen, marked, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    unsafe {
        WaitOnAddress(
            stripe.as_ptr().cast(),
            (&raw const marked).cast(),
            size_of::<u64>(),
            READ_SLEEP_MS,
        );
    }
}

fn read_words<const N: usize>(handle: u64) -> [u32; N] {
    #[cfg(target_arch = "x86_64")]
    if handle.is_multiple_of(16) {
        let mut words = [0; N];
        for (k, part) in words.chunks_mut(4).enumerate() {
            let four: [u32; 4] = unsafe {
                std::mem::transmute(((handle + 16 * k as u64) as *const core::arch::x86_64::__m128i).read_volatile())
            };
            part.copy_from_slice(&four[..part.len()]);
        }
        return words;
    }
    unsafe { (handle as *const [u32; N]).read_unaligned() }
}

#[cfg(feature = "diagnostics")]
pub(crate) static RECORDS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];
#[cfg(feature = "diagnostics")]
pub(crate) const READS_RETRIED: usize = 0;
#[cfg(feature = "diagnostics")]
pub(crate) const EVENT_WRITES: usize = 1;
#[cfg(feature = "diagnostics")]
pub(crate) const EVENT_WRITES_WAITED: usize = 2;
#[cfg(feature = "diagnostics")]
pub(crate) const LINGER_REFUSED: usize = 3;
#[cfg(feature = "diagnostics")]
pub(crate) const REMADE: usize = 4;
#[cfg(feature = "diagnostics")]
pub(crate) const REMADE_KEPT: usize = 5;

#[cfg(feature = "diagnostics")]
pub(crate) fn records_line(frames: f64) {
    let [retried, events, waited, refused, remade, kept] =
        RECORDS.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "  view records per frame: {retried:.2} reads read again for a write under way; {events:.1} written by \
         texture events, {waited:.2} of them after a making of their slot; {refused:.2} ends of a linger refused at \
         the null (the slot held, shown or made again since); {remade:.1} slots made again whatever their record, \
         {kept:.2} of them kept on what they showed"
    );
}

static ENDED: std::sync::Mutex<std::collections::VecDeque<(u64, u32)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
static ENDED_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const ENDED_LOG: usize = 1 << 18;
const ENDED_LOG_SHORT: usize = 1 << 14;

pub(crate) fn ended_count() -> u64 {
    ENDED_COUNT.load(std::sync::atomic::Ordering::SeqCst)
}

pub(crate) fn ended_in(after: u64, upto: u64) -> Option<Vec<u32>> {
    if upto <= after {
        return Some(Vec::new());
    }
    let log = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    if log.front().is_none_or(|e| e.0 > after + 1) {
        return None;
    }
    Some(log.iter().rev().skip_while(|e| e.0 > upto).take_while(|e| e.0 > after).map(|e| e.1).collect())
}

pub(crate) fn entry_at(handle: u64) -> Option<u32> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    (tag == VIEW_TAG && generation >> KIND_SHIFT == 0).then_some(i)
}

pub(crate) fn forget(resource: usize) {
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&resource);
    let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entries) = views.by_resource.remove(&resource) else {
        return;
    };
    let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    for i in entries {
        let (view, generation) = views.list[i as usize].clone();
        if views.index.get(&view) != Some(&i) || !view.resources().contains(&resource) {
            continue;
        }
        views.index.remove(&view);
        views.list[i as usize].1 = ((generation + 1) & GENERATIONS).max(1);
        views.free.push(i);
        let kind = entry_kind(&view);
        views.kinds[kind] = views.kinds[kind].saturating_sub(1);
        note_ended(&mut ended, i);
        stage::forgot(i, generation);
    }
}

fn view_at(i: u32, generation: u32) -> Option<View> {
    match generation >> KIND_SHIFT {
        0 => {
            let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
            let (view, current) = views.list.get(i as usize)?;
            if *current != generation {
                return None;
            }
            let view = view.clone();
            if let Some(read) = views.read.get_mut(i as usize) {
                *read = use_frame() as u32;
            }
            Some(view)
        }
        CONSTANT => Some(constant_of(i, generation)),
        PLACED | MIP => placed_of(i, generation),
        _ => None,
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) enum Named {
    Outside,
    None(u32),
    Ended,
    View(View),
}

#[cfg(feature = "diagnostics")]
pub(crate) fn named(handle: u64) -> Named {
    if !shader_slot(handle).is_some_and(|(heap, _)| !heap.samplers()) {
        return Named::Outside;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return Named::None(tag);
    }
    view_at(i, generation).map_or(Named::Ended, Named::View)
}

pub(crate) fn view(handle: u64) -> Option<View> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return None;
    }
    view_at(i, generation)
}

pub(crate) fn placed_address(i: u32, generation: u32) -> Option<u64> {
    (generation >> KIND_SHIFT == PLACED).then(|| payload(i, generation) & ((1 << PLACED_ADDRESS_BITS) - 1))
}

#[derive(Clone, Copy)]
pub(crate) struct Record {
    pub(crate) i: u32,
    pub(crate) generation: u32,
    pub(crate) carried: [u32; 5],
}

pub(crate) fn staged_record(handle: u64) -> Option<Record> {
    staged_words(read_record::<8>(handle))
}

pub(super) fn staged_words([tag, i, generation, a, b, c, d, e]: [u32; 8]) -> Option<Record> {
    (tag == VIEW_TAG && generation >> KIND_SHIFT != CONSTANT).then_some(Record { i, generation, carried: [a, b, c, d, e] })
}

fn words<const N: usize>(desc: *const [u32; N]) -> Option<[u32; N]> {
    (!desc.is_null()).then(|| unsafe { desc.read_unaligned() })
}

pub(crate) extern "system" fn create_cbv(_: This, desc: *const [u32; 4], handle: u64) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title creates a view");
    if let Some([lo, hi, size, _]) = words(desc) {
        let address = u64::from(lo) | u64::from(hi) << 32;
        record(handle, View::Constant(address, size));
    }
}

pub(crate) extern "system" fn create_srv(
    _: This,
    resource: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title creates a view");
    record(handle, View::Shader(resource as usize, words(desc)));
}

pub(crate) extern "system" fn create_uav(
    _: This,
    resource: This,
    counter: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title creates a view");
    let view = View::Unordered(resource as usize, counter as usize, words(desc));
    record(handle, view);
}

pub(crate) extern "system" fn create_placed_srv(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let (resource, desc) = placed_read(false, resource, desc);
        if crate::textures::mips::is_handle(u64::from(desc[10]) | u64::from(desc[11]) << 32) {
            crate::textures::mips::view_of(&resource, &desc, handle, true);
            return;
        }
        let view = View::Placed(false, resource, desc);
        if crate::textures::events::takes(&view) {
            crate::textures::events::placed(&view);
            if handle != 0 {
                event_record(handle, view);
            }
            return;
        }
        crate::textures::events::left(&view);
        placed_record(handle, view);
    }
}

pub(crate) fn write_mip_view(handle: u64, view: View) {
    event_record(handle, view);
}

fn event_record(handle: u64, view: View) {
    let host = view.clone();
    let [i, generation] = words_for(view);
    let carried = stage::carry(&host, i, generation);
    #[cfg(feature = "diagnostics")]
    RECORDS[EVENT_WRITES].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    apart_from_makings(handle, || {
        crate::textures::events::slot_writing(handle, u64::from(generation) << 32 | u64::from(i));
        write_words(handle, i, generation, Some(carried));
    });
    crate::textures::events::slot_written(handle);
}

fn apart_from_makings<R>(handle: u64, f: impl FnOnce() -> R) -> R {
    let Some((heap, index)) = shader_slot(handle) else {
        return f();
    };
    if let Some(host) = heap.host.get() {
        return match host {
            Some(host) => host.apart(index, f),
            None => f(),
        };
    }
    let pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        Some(Some(host)) => {
            drop(pending);
            host.apart(index, f)
        }
        _ => f(),
    }
}

pub(crate) extern "system" fn create_placed_uav(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let (resource, desc) = placed_read(true, resource, desc);
        placed_record(handle, View::Placed(true, resource, desc));
    }
}

fn placed_record(handle: u64, view: View) {
    if handle == 0 {
        return;
    }
    let host = view.clone();
    let [i, generation] = words_for(view);
    let carried = stage::carry(&host, i, generation);
    write_words(handle, i, generation, Some(carried));
    mirror(handle, host::By::Write);
}

pub(crate) extern "system" fn create_sampler(_: This, desc: *const [u32; 13], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::Sampler(desc));
    }
}

pub(crate) extern "system" fn create_sampler_x(_: This, desc: *const [u32; 27], handle: u64) {
    if let Some(mut desc) = words(desc) {
        crate::device::sampler::capture_quality_bias(&mut desc);
        record(handle, View::ConsoleSampler(desc));
    }
}

pub(crate) extern "system" fn copy_simple(_: This, count: u32, dst: u64, src: u64, kind: u32) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title copies views");
    let step = u64::from(increment(kind).unwrap_or(0));
    let len = u64::from(count) * step;
    if dst != 0 && src != 0 {
        let back = dst > src && dst < src + len;
        for k in 0..u64::from(count) {
            let at = (if back { u64::from(count) - 1 - k } else { k }) * step;
            let _writing = writing(dst + at);
            unsafe { std::ptr::copy((src + at) as *const u8, (dst + at) as *mut u8, step as usize) };
        }
        for i in 0..u64::from(count) {
            mirror(dst + i * step, host::By::Write);
        }
        if kind == VIEWS_KIND {
            crate::submission::tablefill::written(dst, len);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) extern "system" fn copy(
    _: This,
    dst_ranges: u32,
    dst_starts: *const u64,
    dst_sizes: *const u32,
    src_ranges: u32,
    src_starts: *const u64,
    src_sizes: *const u32,
    kind: u32,
) {
    let _zone = kelvaroq_tracy::zone_fine!("views: the title copies views");
    let Some(step) = increment(kind) else {
        return;
    };
    let ranges = |n: u32, starts: *const u64, sizes: *const u32| -> Vec<(u64, u32)> {
        (0..n as usize)
            .map(|i| {
                unsafe {
                    (
                        *starts.add(i),
                        if sizes.is_null() { 1 } else { *sizes.add(i) },
                    )
                }
            })
            .collect()
    };
    if dst_starts.is_null() || src_starts.is_null() {
        return;
    }
    let src = ranges(src_ranges, src_starts, src_sizes);
    let mut dst = ranges(dst_ranges, dst_starts, dst_sizes).into_iter();
    let (mut to, mut room) = dst.next().unwrap_or((0, 0));
    for (mut from, mut left) in src {
        while left > 0 {
            while room == 0 {
                let Some(next) = dst.next() else { return };
                (to, room) = next;
            }
            let n = left.min(room);
            copy_simple(std::ptr::null(), n, to, from, kind);
            let bytes = u64::from(n) * u64::from(step);
            (to, from, room, left) = (to + bytes, from + bytes, room - n, left - n);
        }
    }
}

pub(crate) fn rtv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, RTV_TAG)
}

pub(crate) fn dsv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, DSV_TAG)
}

fn tagged_record(handle: u64, tag: u32) -> Option<RtvRecord> {
    if handle == 0 {
        return None;
    }
    let record = unsafe { (handle as *const RtvRecord).read_unaligned() };
    (record.tag == tag).then_some(record)
}

pub(crate) extern "system" fn create_heap(
    _: This,
    desc_ptr: *const HeapDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(&desc) = (unsafe { desc_ptr.as_ref() }) else {
        return E_INVALIDARG;
    };
    let Some(size) = increment(desc.kind).map(|i| u64::from(i) * u64::from(desc.count.max(1)))
    else {
        return E_INVALIDARG;
    };
    let placement = unsafe { desc_ptr.add(1).cast::<Placement>().read_unaligned() };
    let placed = placement.address != 0 && placement.size == size;
    tracing::debug!(?desc, placed, "descriptor heap: created");
    let (start, memory) = if placed {
        (placement.address, None)
    } else {
        match Memory::zeroed(size, 64) {
            Ok(memory) => (memory.address(), Some(memory)),
            Err(hr) => return hr,
        }
    };
    let visible = desc.flags & SHADER_VISIBLE != 0 && matches!(desc.kind, VIEWS_KIND | SAMPLERS);
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc,
        start,
        memory,
        host: std::sync::OnceLock::new(),
        pending: Default::default(),
    });
    if visible {
        let at = std::ptr::from_ref::<Heap>(&heap) as usize;
        shader_heaps_change(|heaps| heaps.push((start, start + size, at)));
    }
    object::hand_out(DESCRIPTOR_HEAP, heap, iid, &HEAP_IIDS, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &HEAP_IIDS).then_some(this);
    object::answer(DESCRIPTOR_HEAP, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Heap>(this)
}
extern "system" fn desc(this: This, out: *mut HeapDesc) {
    if !out.is_null() {
        unsafe { out.write(heap(this).desc) };
    }
}
extern "system" fn start(this: This) -> u64 {
    heap(this).start
}

static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<DESCRIPTOR_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const ();
    f[8] = desc as *const ();
    f[9] = start as *const ();
    f[10] = start as *const ();
    Table(f)
};
