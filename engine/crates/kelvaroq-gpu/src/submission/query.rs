// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::device::object::{self, E_INVALIDARG, HRESULT, Iid, Object, QUERY_HEAP, Table, This, guid};
use crate::textures::resource::PAGEABLE_IIDS;

const QUERY_HEAP_INTERFACES: [Iid; 4] = [
    guid(
        0x0d9658ae,
        0xed45,
        0x469e,
        [0xa6, 0x1d, 0x97, 0x0e, 0xc5, 0x83, 0xca, 0xb4],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

pub(crate) const OCCLUSION: u32 = 0;
pub(crate) const BINARY_OCCLUSION: u32 = 1;
pub(crate) const TIMESTAMP: u32 = 2;
pub(crate) const PIPELINE_STATISTICS: u32 = 3;
const OCCLUSION_HEAP_TYPE: u32 = 0;

pub(crate) const OLD: u64 = 1 << 20;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Desc {
    kind: u32,
    count: u32,
    nodes: u32,
}

pub(crate) struct Answers {
    words: Box<[[AtomicU64; 2]]>,
}

impl Answers {
    fn answer(&self, index: u32) -> usize {
        std::ptr::from_ref(&self.words[index as usize][0]) as usize
    }
    #[cfg(feature = "diagnostics")]
    fn pending(&self, index: u32) -> &AtomicU64 {
        &self.words[index as usize][1]
    }
}

#[repr(C)]
struct GuestQueryHeap {
    object: Object,
    desc: Desc,
    answers: Arc<Answers>,
}

fn heap<'a>(this: This) -> Option<&'a GuestQueryHeap> {
    if this.is_null() {
        return None;
    }
    let ours = unsafe { &*this }.table() == FUNCTIONS.0.as_ptr();
    ours.then(|| unsafe { &*this.cast::<GuestQueryHeap>() })
}

fn occlusion_heap<'a>(this: This, index: u32) -> Option<&'a GuestQueryHeap> {
    let heap = heap(this).filter(|h| h.desc.kind == OCCLUSION_HEAP_TYPE)?;
    if index >= heap.desc.count {
        count(QUERY_BEYOND, 1);
        return None;
    }
    Some(heap)
}

pub(crate) extern "system" fn create(
    _: This,
    desc: *const Desc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "query heap: created");
    let words = (0..desc.count).map(|_| [AtomicU64::new(OLD), AtomicU64::new(0)]).collect();
    let heap = Box::new(GuestQueryHeap {
        object: Object::new(&FUNCTIONS),
        desc,
        answers: Arc::new(Answers { words }),
    });
    object::hand_out(QUERY_HEAP, heap, iid, &QUERY_HEAP_INTERFACES, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        QUERY_HEAP,
        iid,
        object::is(iid, &QUERY_HEAP_INTERFACES).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<GuestQueryHeap>(this)
}

static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<QUERY_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const ();
    Table(f)
};

pub(crate) fn resolved(this: This, kind: u32, first: u32, n: u32) -> Option<(Arc<Answers>, Vec<usize>)> {
    count(QUERY_RESOLVES + type_counter_index(kind), 1);
    count(QUERY_RESOLVED + type_counter_index(kind), u64::from(n));
    if kind != OCCLUSION {
        return None;
    }
    let heap = heap(this).filter(|h| h.desc.kind == OCCLUSION_HEAP_TYPE)?;
    let end = first.saturating_add(n);
    let inside = end.min(heap.desc.count);
    count(QUERY_RESOLVED_BEYOND, u64::from(end - inside.max(first)));
    let at = (first..inside).map(|i| heap.answers.answer(i)).collect();
    Some((heap.answers.clone(), at))
}

pub(crate) fn landed(at: usize) -> u64 {
    let value = unsafe { &*(at as *const AtomicU64) }.load(Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        let pending = unsafe { &*((at + 8) as *const AtomicU64) }.load(Ordering::Relaxed);
        if pending != 0 {
            count(QUERY_LATE, 1);
        }
        let band = match value {
            0 => 0,
            1..=16 => 1,
            17..=1023 => 2,
            _ => 3,
        };
        count(QUERY_BANDS + band, 1);
    }
    value
}

const CHUNK_SLOTS: u32 = 512;

const MAX_OPEN_QUERIES: usize = 64;

#[derive(Default)]
pub(crate) struct OnList {
    state: std::sync::Mutex<QueryState>,
    open: std::sync::atomic::AtomicBool,
}

impl OnList {
    pub(crate) fn open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }
    pub(crate) fn hold(&self, answers: Arc<Answers>) {
        self.state().hold(&answers);
    }
    fn state(&self) -> std::sync::MutexGuard<'_, QueryState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Default)]
struct QueryState {
    chunks: Vec<HostQueryChunk>,
    used: u32,
    open: Vec<OpenGuestQuery>,
    segment: Option<u32>,
    held: Vec<Arc<Answers>>,
}

struct HostQueryChunk {
    heap: windows::Win32::Graphics::Direct3D12::ID3D12QueryHeap,
    back: windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    data: *const u64,
}

unsafe impl Send for HostQueryChunk {}

pub(crate) struct OpenGuestQuery {
    answers: Arc<Answers>,
    index: u32,
    draws: u64,
    recorded: u64,
    slots: Vec<u32>,
    fresh: bool,
    segments: u32,
    cut: bool,
    lost: bool,
}

impl QueryState {
    fn hold(&mut self, answers: &Arc<Answers>) {
        if !self.held.iter().any(|a| Arc::ptr_eq(a, answers)) {
            self.held.push(answers.clone());
        }
    }

    fn flush(&self, list: &crate::host::HostList, o: &mut OpenGuestQuery) {
        let at = o.answers.answer(o.index) as *mut u8;
        if std::mem::take(&mut o.fresh) {
            list.defer_write(at, crate::submission::queue::Written::Own(0), 8);
        }
        for slot in o.slots.drain(..) {
            let chunk = &self.chunks[(slot / CHUNK_SLOTS) as usize];
            let from = unsafe { chunk.data.add((slot % CHUNK_SLOTS) as usize) } as usize;
            list.defer_write(at, crate::submission::queue::Written::Add(from), 8);
        }
    }

    fn end_host_query(&mut self, list: &crate::host::HostList) {
        let Some(slot) = self.segment.take() else { return };
        let chunk = &self.chunks[(slot / CHUNK_SLOTS) as usize];
        let (heap, index) = (chunk.heap.clone(), slot % CHUNK_SLOTS);
        list.list.call(move |l| unsafe {
            l.EndQuery(&heap, windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_OCCLUSION, index)
        });
        for q in &mut self.open {
            q.segments += 1;
            q.slots.push(slot);
        }
    }

    fn begin_host_query(&mut self, list: &crate::host::HostList) {
        if self.open.is_empty() {
            return;
        }
        let slot = self.used;
        if (slot / CHUNK_SLOTS) as usize >= self.chunks.len() {
            match make_chunk() {
                Some(c) => self.chunks.push(c),
                None => {
                    for q in &mut self.open {
                        q.lost = true;
                    }
                    return;
                }
            }
        }
        self.used += 1;
        #[cfg(feature = "diagnostics")]
        {
            count(QUERY_SEGMENTS, 1);
            PEAK_LIST_SLOTS.fetch_max(u64::from(self.used), Ordering::Relaxed);
        }
        let chunk = &self.chunks[(slot / CHUNK_SLOTS) as usize];
        let (heap, index) = (chunk.heap.clone(), slot % CHUNK_SLOTS);
        list.list.call(move |l| unsafe {
            l.BeginQuery(&heap, windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_OCCLUSION, index)
        });
        self.segment = Some(slot);
    }
}

fn complete_query(list: &crate::host::HostList, q: &OpenGuestQuery) {
    #[cfg(feature = "diagnostics")]
    {
        if q.segments > 1 {
            count(QUERY_SPLIT, 1);
        }
        if q.cut {
            count(QUERY_CUT, 1);
        }
        if q.recorded < q.draws {
            count(QUERY_SOME_DROPPED, 1);
        }
    }
    let why = if q.lost {
        Some(QUERY_NO_SLOT)
    } else if q.draws > 0 && q.recorded == 0 {
        Some(QUERY_NONE_DRAWN)
    } else {
        None
    };
    if let Some(why) = why {
        count(why, 1);
        list.defer_write(q.answers.answer(q.index) as *mut u8, crate::submission::queue::Written::Own(OLD), 8);
    }
}

fn make_chunk() -> Option<HostQueryChunk> {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    let device = &crate::host::host()?.device;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let mut back: Option<ID3D12Resource> = None;
    let mut data = std::ptr::null_mut();
    let readback = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: u64::from(CHUNK_SLOTS) * 8,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let made = unsafe {
        device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_OCCLUSION, Count: CHUNK_SLOTS, NodeMask: 0 },
                &mut heap,
            )
            .and_then(|()| {
                device.CreateCommittedResource(
                    &readback,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut back,
                )
            })
            .and_then(|()| back.as_ref().ok_or_else(windows::core::Error::empty)?.Map(0, None, Some(&mut data)))
    };
    if let Err(e) = made {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!(error = %e, "occlusion queries: no host query heap, the title's queries answer a million samples"));
        return None;
    }
    count(QUERY_CHUNKS, 1);
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::ReadBack, &readback, back.as_ref()?);
    crate::host::name(back.as_ref()?, || "host occlusion query results".into());
    Some(HostQueryChunk { heap: heap?, back: back?, data: data.cast() })
}

pub(crate) fn begin(list: &crate::host::HostList, heap: This, kind: u32, index: u32) {
    count(QUERY_BEGINS + type_counter_index(kind), 1);
    if kind != OCCLUSION {
        return;
    }
    let Some(heap) = occlusion_heap(heap, index) else { return };
    let mut q = list.queries().state();
    q.hold(&heap.answers);
    q.end_host_query(list);
    if let Some(at) = q.open.iter().position(|o| Arc::ptr_eq(&o.answers, &heap.answers) && o.index == index) {
        q.open.remove(at);
        count(QUERY_TWICE, 1);
    }
    if q.open.len() >= MAX_OPEN_QUERIES {
        count(QUERY_FULL, 1);
        list.defer_write(heap.answers.answer(index) as *mut u8, crate::submission::queue::Written::Own(OLD), 8);
        q.begin_host_query(list);
        return;
    }
    #[cfg(feature = "diagnostics")]
    if !q.open.is_empty() {
        count(QUERY_NESTED, 1);
        DEEPEST_NESTING.fetch_max(q.open.len() as u64 + 1, Ordering::Relaxed);
    }
    q.open.push(OpenGuestQuery {
        answers: heap.answers.clone(),
        index,
        draws: 0,
        recorded: 0,
        slots: Vec::new(),
        fresh: true,
        segments: 0,
        cut: false,
        lost: false,
    });
    q.begin_host_query(list);
    list.queries().open.store(true, Ordering::Relaxed);
}

pub(crate) fn end(list: &crate::host::HostList, heap: This, kind: u32, index: u32) {
    count(QUERY_ENDS + type_counter_index(kind), 1);
    if kind != OCCLUSION {
        return;
    }
    let Some(heap) = occlusion_heap(heap, index) else { return };
    let mut q = list.queries().state();
    q.hold(&heap.answers);
    match q.open.iter().position(|o| Arc::ptr_eq(&o.answers, &heap.answers) && o.index == index) {
        None => {
            count(QUERY_UNBEGUN, 1);
            list.defer_write(heap.answers.answer(index) as *mut u8, crate::submission::queue::Written::Own(OLD), 8);
        }
        Some(at) => {
            q.end_host_query(list);
            let mut o = q.open.remove(at);
            q.flush(list, &mut o);
            complete_query(list, &o);
            q.begin_host_query(list);
        }
    }
    list.queries().open.store(!q.open.is_empty(), Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        heap.answers.pending(index).store(1, Ordering::Relaxed);
        let at = std::ptr::from_ref(heap.answers.pending(index)) as *mut u8;
        list.defer_write(at, crate::submission::queue::Written::Own(0), 8);
    }
}

pub(crate) fn drawn(list: &crate::host::HostList, ran: bool, what: impl FnOnce() -> String) {
    let mut q = list.queries().state();
    if q.open.is_empty() {
        return;
    }
    for o in &mut q.open {
        o.draws += 1;
        o.recorded += u64::from(ran);
    }
    drop(q);
    #[cfg(feature = "diagnostics")]
    {
        count(QUERY_DRAWS, 1);
        if !ran {
            count(QUERY_DRAWS_DROPPED, 1);
        }
        *DRAWS_IN_QUERIES.lock().unwrap_or_else(|e| e.into_inner()).entry(what()).or_default() += 1;
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = what;
}

pub(crate) fn outside(list: &crate::host::HostList, work: impl FnOnce()) {
    if !list.queries().open() {
        return work();
    }
    list.queries().state().end_host_query(list);
    work();
    list.queries().state().begin_host_query(list);
}

pub(crate) fn hand_over(list: &crate::host::HostList) -> Vec<OpenGuestQuery> {
    if !crate::host::compute_queue::asynchronous() || list.queries().open() {
        list.list.require_direct();
    }
    let mut q = list.queries().state();
    q.end_host_query(list);
    list.queries().open.store(false, Ordering::Relaxed);
    let mut open = std::mem::take(&mut q.open);
    for o in &mut open {
        q.flush(list, o);
        o.cut = true;
    }
    open
}

pub(crate) fn take_over(list: &crate::host::HostList, open: Vec<OpenGuestQuery>) {
    if open.is_empty() {
        return;
    }
    let mut q = list.queries().state();
    for o in &open {
        q.hold(&o.answers);
    }
    q.open = open;
    q.begin_host_query(list);
    list.queries().open.store(true, Ordering::Relaxed);
}

pub(crate) fn close(list: &crate::host::HostList) {
    use windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_OCCLUSION;
    let mut q = list.queries().state();
    if q.used == 0 && q.open.is_empty() {
        return;
    }
    q.end_host_query(list);
    list.queries().open.store(false, Ordering::Relaxed);
    for o in std::mem::take(&mut q.open) {
        count(QUERY_OPEN_AT_CLOSE, 1);
        list.defer_write(o.answers.answer(o.index) as *mut u8, crate::submission::queue::Written::Own(OLD), 8);
    }
    let used = q.used;
    for (i, chunk) in q.chunks.iter().enumerate() {
        let from = i as u32 * CHUNK_SLOTS;
        if from >= used {
            break;
        }
        let (heap, back, count) = (chunk.heap.clone(), chunk.back.clone(), (used - from).min(CHUNK_SLOTS));
        list.list.call(move |l| unsafe { l.ResolveQueryData(&heap, D3D12_QUERY_TYPE_OCCLUSION, 0, count, &back, 0) });
    }
}

pub(crate) fn reset(list: &crate::host::HostList) {
    let mut q = list.queries().state();
    q.used = 0;
    q.segment = None;
    q.open.clear();
    q.held.clear();
    list.queries().open.store(false, Ordering::Relaxed);
}

const QUERY_BEGINS: usize = 0;
const QUERY_ENDS: usize = 5;
const QUERY_RESOLVES: usize = 10;
const QUERY_RESOLVED: usize = 15;
const QUERY_BEYOND: usize = 20;
const QUERY_RESOLVED_BEYOND: usize = 21;
#[cfg(feature = "diagnostics")]
const QUERY_NESTED: usize = 22;
#[cfg(feature = "diagnostics")]
const QUERY_SEGMENTS: usize = 23;
#[cfg(feature = "diagnostics")]
const QUERY_SPLIT: usize = 24;
#[cfg(feature = "diagnostics")]
const QUERY_CUT: usize = 25;
const QUERY_OPEN_AT_CLOSE: usize = 26;
const QUERY_UNBEGUN: usize = 27;
const QUERY_NONE_DRAWN: usize = 28;
const QUERY_NO_SLOT: usize = 29;
const QUERY_FULL: usize = 30;
const QUERY_TWICE: usize = 31;
#[cfg(feature = "diagnostics")]
const QUERY_SOME_DROPPED: usize = 32;
#[cfg(feature = "diagnostics")]
const QUERY_BANDS: usize = 33;
#[cfg(feature = "diagnostics")]
const QUERY_LATE: usize = 37;
#[cfg(feature = "diagnostics")]
const QUERY_DRAWS: usize = 38;
#[cfg(feature = "diagnostics")]
const QUERY_DRAWS_DROPPED: usize = 39;
const QUERY_CHUNKS: usize = 40;
#[cfg(feature = "diagnostics")]
const QUERY_COUNTER_COUNT: usize = 41;

#[cfg(feature = "diagnostics")]
static C: [AtomicU64; QUERY_COUNTER_COUNT] = [const { AtomicU64::new(0) }; QUERY_COUNTER_COUNT];

#[cfg(feature = "diagnostics")]
static PEAK_LIST_SLOTS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
static DEEPEST_NESTING: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
static DRAWS_IN_QUERIES: std::sync::Mutex<std::collections::BTreeMap<String, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

fn count(at: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    C[at].fetch_add(n, Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (at, n);
}

fn type_counter_index(kind: u32) -> usize {
    match kind {
        OCCLUSION | BINARY_OCCLUSION | TIMESTAMP | PIPELINE_STATISTICS => kind as usize,
        _ => 4,
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let c: Vec<u64> = C.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let per = |i: usize| c[i] as f64 / frames;
    let types = |from: usize| {
        format!(
            "occlusion {:.1}, binary {:.1}, timestamp {:.1}, statistics {:.1}, other {:.1}",
            per(from),
            per(from + 1),
            per(from + 2),
            per(from + 3),
            per(from + 4)
        )
    };
    let mut inside: Vec<(String, u64)> =
        std::mem::take(&mut *DRAWS_IN_QUERIES.lock().unwrap_or_else(|e| e.into_inner())).into_iter().collect();
    inside.sort_by(|a, b| b.1.cmp(&a.1));
    let shown: Vec<String> =
        inside.iter().take(6).map(|(what, n)| format!("{:.1} [{what}]", *n as f64 / frames)).collect();
    tracing::debug!(
        "  occlusion queries on the host, per frame: begins {}; ends {}; resolves {} of queries {}; outside the \
         heap's count: begun or ended {:.1}, resolved {:.1}; nesting: begins with another open {:.1}, deepest {}; \
         segments {:.1}; queries in more than one segment {:.1}, spanning a cut {:.1}; not counted (old answer): \
         open at a host list's close {:.1}, ended without a begin on the list {:.1}, no title draw reached the host \
         {:.1}, no host slot {:.1}, open set full {:.1}, begun again while open {:.1}; queries with some draws \
         dropped {:.1}; answers stored by value: 0 {:.1}, 1-16 {:.1}, 17-1023 {:.1}, 1024 or more {:.1}, with the \
         ending list not landed {:.1}; host slots at most {} a list, chunks made {:.1}; draws inside {:.1} (dropped \
         {:.1}), by host pipeline: {}",
        types(QUERY_BEGINS),
        types(QUERY_ENDS),
        types(QUERY_RESOLVES),
        types(QUERY_RESOLVED),
        per(QUERY_BEYOND),
        per(QUERY_RESOLVED_BEYOND),
        per(QUERY_NESTED),
        DEEPEST_NESTING.swap(0, Ordering::Relaxed),
        per(QUERY_SEGMENTS),
        per(QUERY_SPLIT),
        per(QUERY_CUT),
        per(QUERY_OPEN_AT_CLOSE),
        per(QUERY_UNBEGUN),
        per(QUERY_NONE_DRAWN),
        per(QUERY_NO_SLOT),
        per(QUERY_FULL),
        per(QUERY_TWICE),
        per(QUERY_SOME_DROPPED),
        per(QUERY_BANDS),
        per(QUERY_BANDS + 1),
        per(QUERY_BANDS + 2),
        per(QUERY_BANDS + 3),
        per(QUERY_LATE),
        PEAK_LIST_SLOTS.swap(0, Ordering::Relaxed),
        per(QUERY_CHUNKS),
        per(QUERY_DRAWS),
        per(QUERY_DRAWS_DROPPED),
        if shown.is_empty() { "none".to_owned() } else { shown.join(", ") },
    );
}
