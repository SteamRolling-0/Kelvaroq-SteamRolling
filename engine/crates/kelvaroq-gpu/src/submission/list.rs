// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::mem::offset_of;

use crate::device::object::{
    self, ALLOCATOR, E_INVALIDARG, HRESULT, Iid, LIST, Object, S_OK, Table, This, guid,
};
use crate::submission::queue::Written;
use crate::textures::resource::PAGEABLE_IIDS;

mod readback_order;

const ALLOCATOR_IIDS: [Iid; 4] = [
    guid(
        0x6102dee4,
        0xaf59,
        0x4b09,
        [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

const LIST_IIDS: [Iid; 10] = [
    guid(
        0x7116d91c,
        0xe7e4,
        0x47ce,
        [0xb8, 0xc6, 0xec, 0x81, 0x68, 0xf4, 0x37, 0xe5],
    ),
    guid(
        0x5b160d0f,
        0xac1b,
        0x4185,
        [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
    ),
    guid(
        0x553103fb,
        0x1fe7,
        0x4557,
        [0xbb, 0x38, 0x94, 0x6d, 0x7d, 0x0e, 0x7c, 0xa7],
    ),
    guid(
        0x38c3e585,
        0xff17,
        0x412c,
        [0x91, 0x50, 0x4f, 0xc6, 0xf9, 0xd7, 0x2a, 0x28],
    ),
    guid(
        0x6fda83a7,
        0xb84c,
        0x4e38,
        [0x9a, 0xc8, 0xc7, 0xbd, 0x22, 0x01, 0x6b, 0x3d],
    ),
    guid(
        0x8754318e,
        0xd3a9,
        0x4541,
        [0x98, 0xcf, 0x64, 0x5b, 0x50, 0xdc, 0x48, 0x74],
    ),
    guid(
        0x55050859,
        0x4024,
        0x474c,
        [0x98, 0xcf, 0x64, 0x5b, 0x51, 0xdc, 0x48, 0x74],
    ),
    guid(
        0xc3827890,
        0x4024,
        0x474c,
        [0x98, 0xcf, 0x64, 0x5b, 0x51, 0xdc, 0x48, 0x74],
    ),
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Allocator {
    object: Object,
    kind: u32,
}

#[repr(C)]
struct List {
    object: Object,
    kind: u32,
    put: [u64; 5],
    reserved: [u32; 64],
    graphics_root_headers: [u32; 128],
    compute_root_headers: [u32; 128],
    pipeline_shadow: [u32; 8],
    newer: [u32; 256],
    uploads: std::sync::Mutex<Vec<Vec<u8>>>,
    host: Option<crate::host::HostList>,
    state: std::sync::Mutex<crate::submission::draw::State>,
    earlier: Vec<Part>,
    gate: Vec<ValueWait>,
    taken: std::sync::atomic::AtomicBool,
    worked: std::sync::atomic::AtomicBool,
    syncs: std::sync::atomic::AtomicU32,
}

struct Part {
    waits: Vec<ValueWait>,
    host: crate::host::HostList,
}
const _: () = assert!(offset_of!(List, put) == 0x18);
const _: () = assert!(offset_of!(List, pipeline_shadow) + 32 == 0x560);

pub(crate) fn with_state(this: This, f: impl FnOnce(&crate::host::HostList, &mut crate::submission::draw::State)) {
    let Some(list) = host_list(this) else { return };
    if crate::host::arc::commands::on() {
        list.add_arc_units(1);
    }
    #[cfg(feature = "diagnostics")]
    let started = std::time::Instant::now();
    let state = unsafe { &(*this.cast::<List>()).state };
    f(list, &mut state.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::record_list_call(started);
}

pub(crate) fn tables_done(lists: &[This]) {
    for &this in lists {
        if this.is_null() {
            continue;
        }
        let list = unsafe { &*this.cast::<List>() };
        if !waits_in(list) {
            list.state.lock().unwrap_or_else(|e| e.into_inner()).tables_done();
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn host_parts(this: This) -> Vec<usize> {
    use windows::core::Interface;
    if this.is_null() {
        return Vec::new();
    }
    let list = unsafe { &*this.cast::<List>() };
    (list.earlier.iter().map(|p| &p.host).chain(list.host.as_ref()))
        .map(|h| h.list.as_raw() as usize)
        .collect()
}

pub(crate) fn host_list<'a>(this: This) -> Option<&'a crate::host::HostList> {
    if this.is_null() {
        return None;
    }
    unsafe { (*this.cast::<List>()).host.as_ref() }
}

pub(crate) fn host_lists_of<'a>(this: This) -> Vec<&'a crate::host::HostList> {
    if this.is_null() {
        return Vec::new();
    }
    let list = unsafe { &*this.cast::<List>() };
    list.earlier.iter().map(|p| &p.host).chain(list.host.as_ref()).collect()
}

pub(crate) fn with_recording<R>(
    this: This,
    f: impl FnOnce(&crate::host::HostList, &mut crate::submission::draw::State) -> R,
) -> Option<R> {
    if this.is_null() {
        return None;
    }
    let table = unsafe { this.cast::<*const ()>().read() };
    if table != LIST_FUNCTIONS.0.as_ptr().cast() && table != NEWER_LIST_FUNCTIONS.0.as_ptr().cast() {
        return None;
    }
    let list = unsafe { &*this.cast::<List>() };
    let host = list.host.as_ref()?;
    let mut state = list.state.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(host, &mut state))
}

pub(crate) struct Detached {
    host: crate::host::HostList,
    _uploads: Vec<Vec<u8>>,
    _state: Option<crate::submission::draw::State>,
}

impl Detached {
    pub(crate) fn host(&self) -> &crate::host::HostList {
        &self.host
    }

    #[cfg(test)]
    pub(crate) fn for_test(host: crate::host::HostList) -> Detached {
        Detached { host, _uploads: Vec::new(), _state: None }
    }
}

struct Idle(crate::host::HostList, u64);

unsafe impl Send for Idle {}

static IDLE: std::sync::Mutex<(Vec<Idle>, u64)> = std::sync::Mutex::new((Vec::new(), 0));

const IDLE_MOST: (usize, u64) = (1024, 256 << 20);

static SPARE_STATES: std::sync::Mutex<Vec<crate::submission::draw::State>> = std::sync::Mutex::new(Vec::new());

fn spare_state() -> crate::submission::draw::State {
    SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner()).pop().unwrap_or_default()
}

const SPARE_ROOMY: usize = 256;

static DETACHED_ROOM: crate::room::Room<Detached> = crate::room::Room::new(32, 2048);

pub(crate) fn spare_counts() -> [usize; 2] {
    [SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner()).len(), IDLE.lock().unwrap_or_else(|e| e.into_inner()).0.len()]
}

fn idle_list() -> Option<crate::host::HostList> {
    let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
    let Idle(list, bytes) = idle.0.pop()?;
    idle.1 -= bytes;
    Some(list)
}

#[cfg(test)]
pub(crate) fn fresh_for_test() -> crate::host::HostList {
    fresh_list().expect("open graphics list")
}

fn fresh_list() -> Option<crate::host::HostList> {
    match idle_list() {
        Some(list) => {
            list.open();
            Some(list)
        }
        None => crate::host::host().and_then(|h| h.new_list().ok()),
    }
}

fn spare_list() -> Option<crate::host::HostList> {
    idle_list().or_else(|| crate::host::host().and_then(|h| h.new_closed_list().ok()))
}

pub(crate) fn recycle(mut lists: Vec<Detached>, ran: &[usize]) {
    let ran = super::recycling::Ran::new(ran, lists.len(), super::recycling::enabled());
    for (i, Detached { host, _uploads, _state }) in lists.drain(..).enumerate() {
        if let Some(mut state) = _state {
            state.clear();
            let mut spare = SPARE_STATES.lock().unwrap_or_else(|e| e.into_inner());
            if spare.len() < IDLE_MOST.0 {
                spare.push(state);
                if let Some(deep) = spare.len().checked_sub(SPARE_ROOMY + 1) {
                    spare[deep].let_list_room_go();
                }
            }
        }
        drop(_uploads);
        if !ran.contains(i) {
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::HostListsNotRun, 1);
            continue;
        }
        let keep = crate::host::arc::commands::keep();
        if !keep && IDLE.lock().unwrap_or_else(|e| e.into_inner()).0.len() >= IDLE_MOST.0 {
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::HostListsOver, 1);
            continue;
        }
        host.release();
        let bytes = host.scratch_kept();
        let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
        if keep || (idle.0.len() < IDLE_MOST.0 && idle.1 + bytes <= IDLE_MOST.1) {
            idle.0.push(Idle(host, bytes));
            idle.1 += bytes;
        } else {
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::HostListsOver, 1);
        }
    }
    DETACHED_ROOM.give(lists);
}

fn cut(this: This, wait: ValueWait) {
    waited_at(&wait);
    if this.is_null() {
        return;
    }
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    if current.untouched() {
        list.gate.push(wait);
        return;
    }
    let Some(fresh) = fresh_list() else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!("command lists: no host list for the part after a wait; the wait moves to the part's start (said once)"));
        list.gate.push(wait);
        return;
    };
    let open = crate::submission::query::hand_over(current);
    current.close();
    static CUTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if CUTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        tracing::debug!(parts = list.earlier.len() + 2, "command lists: a list is cut at a wait for a memory value");
    }
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::replace(&mut list.gate, vec![wait]);
        list.earlier.push(Part { waits, host: done });
    }
    if let Some(host) = list.host.as_ref() {
        begin_part(host);
        list.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replay(host);
        crate::submission::query::take_over(host, open);
    }
}

fn begin_part(host: &crate::host::HostList) {
    if crate::submission::record_workers::wide() {
        host.list.begin_direct(crate::diag::gpu_markers::on());
    }
}

static WAITED: std::sync::Mutex<Option<std::collections::HashSet<u64>>> = std::sync::Mutex::new(None);

fn waited_at(wait: &ValueWait) {
    let (address, bytes) = wait.place();
    if address == 0 {
        return;
    }
    let mut waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
    let words = waited.get_or_insert_with(Default::default);
    for word in (address as u64 & !7..address as u64 + bytes as u64).step_by(8) {
        words.insert(word);
    }
}

fn waited(address: u64, bytes: usize) -> bool {
    let waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(words) = waited.as_ref() else {
        return false;
    };
    (address & !7..address + bytes as u64).step_by(8).any(|word| words.contains(&word))
}

fn end_at_write(this: This, address: u64, what: Written, bytes: usize) {
    use crate::submission::queue::host_queues::{WRITE_ENDED, WRITE_JOINED, WRITE_NO_LIST, write};
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    if list.gate.is_empty()
        && current.untouched()
        && let Some(last) = list.earlier.last()
        && last.host.ends_at_write()
    {
        defer_write_on(&last.host, address, what, bytes);
        write(WRITE_JOINED);
        return;
    }
    defer_write_on(current, address, what, bytes);
    let Some(fresh) = fresh_list() else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "command lists: no host list for the part after a bottom-of-pipe write; it counts when its list has run \
                 (said once)"
            )
        });
        write(WRITE_NO_LIST);
        return;
    };
    let open = crate::submission::query::hand_over(current);
    current.end_at_write();
    current.close();
    static ENDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if ENDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
        tracing::debug!(
            parts = list.earlier.len() + 2,
            address = format_args!("{address:#x}"),
            "command lists: a host list ends at a bottom-of-pipe write a queue may wait for"
        );
    }
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::take(&mut list.gate);
        list.earlier.push(Part { waits, host: done });
    }
    if let Some(host) = list.host.as_ref() {
        begin_part(host);
        list.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replay(host);
        crate::submission::query::take_over(host, open);
    }
    write(WRITE_ENDED);
}

pub(crate) fn cut_when_long(this: This, units: u64) {
    let limit = crate::host::arc::commands::units();
    if limit == 0 || this.is_null() {
        return;
    }
    let list = unsafe { &mut *this.cast_mut().cast::<List>() };
    let Some(current) = list.host.as_ref() else {
        return;
    };
    let so_far = current.arc_units();
    if !crate::host::arc::commands::goes_on(limit, so_far, units) || current.untouched() {
        current.add_arc_units(units);
        return;
    }
    let Some(fresh) = fresh_list() else {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!("command lists: no host list to go on in past the Arc unit limit (said once)"));
        current.add_arc_units(units);
        return;
    };
    let open = crate::submission::query::hand_over(current);
    current.close();
    crate::host::arc::commands::cut_made(so_far);
    if let Some(done) = list.host.replace(fresh) {
        let waits = std::mem::take(&mut list.gate);
        list.earlier.push(Part { waits, host: done });
    }
    if let Some(host) = list.host.as_ref() {
        begin_part(host);
        list.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replay(host);
        crate::submission::query::take_over(host, open);
        host.add_arc_units(units);
    }
}

fn waits_in(list: &List) -> bool {
    !list.gate.is_empty() || list.earlier.iter().any(|p| !p.waits.is_empty())
}

pub(crate) fn cut_list(this: This) -> bool {
    if this.is_null() {
        return false;
    }
    waits_in(unsafe { &*this.cast::<List>() })
}

pub(crate) type Parts = Vec<(Vec<ValueWait>, Vec<Detached>, Vec<usize>)>;

pub(crate) fn detach_parts(lists: &[This]) -> Parts {
    let mut parts: Parts = vec![(Vec::new(), Vec::new(), Vec::new())];
    let mut seen: Vec<(This, Option<(usize, Vec<usize>)>)> = Vec::new();
    for &this in lists {
        if this.is_null() {
            continue;
        }
        if let Some((_, at)) = seen.iter().find(|(t, _)| *t == this) {
            match at {
                Some((entry, places)) if entry + 1 == parts.len() => parts[*entry].2.extend_from_slice(places),
                _ => {
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| {
                        tracing::warn!(
                            "command lists: a list named twice by a submission that waits for memory values runs once \
                             (said once)"
                        )
                    });
                }
            }
            continue;
        }
        let Some(fresh) = spare_list() else {
            continue;
        };
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let gate = std::mem::take(&mut list.gate);
        let uploads = std::mem::take(&mut *list.uploads.lock().unwrap_or_else(|e| e.into_inner()));
        let spare = spare_state();
        let state = std::mem::replace(&mut *list.state.lock().unwrap_or_else(|e| e.into_inner()), spare);
        let single = gate.is_empty() && earlier.iter().all(|part| part.waits.is_empty());
        let mut pieces: Vec<(Vec<ValueWait>, Detached)> = earlier
            .into_iter()
            .map(|part| {
                (
                    part.waits,
                    Detached {
                        host: part.host,
                        _uploads: Vec::new(),
                        _state: None,
                    },
                )
            })
            .collect();
        pieces.push((
            gate,
            Detached {
                host,
                _uploads: uploads,
                _state: Some(state),
            },
        ));
        let mut places = Vec::new();
        for (waits, detached) in pieces {
            if !waits.is_empty() {
                parts.push((waits, Vec::new(), Vec::new()));
            }
            let entry = parts.len() - 1;
            let (_, taken, order) = &mut parts[entry];
            let place = taken.len();
            order.push(place);
            taken.push(detached);
            places.push(place);
        }
        seen.push((this, single.then(|| (parts.len() - 1, places))));
    }
    parts.retain(|(_, taken, _)| !taken.is_empty());
    parts
}

fn taking(list: &List, host: &crate::host::HostList) {
    use std::sync::atomic::Ordering::Relaxed;
    let again = list.taken.swap(true, Relaxed);
    if !again {
        list.worked.store(!host.untouched(), Relaxed);
    }
    host.mark(crate::host::Repeat {
        syncs: list.syncs.load(Relaxed) > 0,
        again,
        worked: again && list.worked.load(Relaxed),
    });
}

pub(crate) fn detach(lists: &[This]) -> (Vec<Detached>, Vec<usize>) {
    let mut taken: Vec<Detached> = DETACHED_ROOM.take(lists.len());
    let mut seen: Vec<(This, Vec<usize>)> = Vec::new();
    let mut order = Vec::new();
    for &this in lists {
        if this.is_null() {
            continue;
        }
        if let Some((_, places)) = seen.iter().find(|(t, _)| *t == this) {
            order.extend_from_slice(places);
            continue;
        }
        let Some(fresh) = spare_list() else {
            continue;
        };
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        let Some(host) = list.host.replace(fresh) else {
            continue;
        };
        taking(list, list.earlier.first().map_or(&host, |part| &part.host));
        let earlier = std::mem::take(&mut list.earlier);
        let uploads = std::mem::take(&mut *list.uploads.lock().unwrap_or_else(|e| e.into_inner()));
        let spare = spare_state();
        let state = std::mem::replace(&mut *list.state.lock().unwrap_or_else(|e| e.into_inner()), spare);
        let mut places = Vec::with_capacity(earlier.len() + 1);
        for part in earlier {
            places.push(taken.len());
            taken.push(Detached {
                host: part.host,
                _uploads: Vec::new(),
                _state: None,
            });
        }
        places.push(taken.len());
        taken.push(Detached {
            host,
            _uploads: uploads,
            _state: Some(state),
        });
        order.extend_from_slice(&places);
        seen.push((this, places));
    }
    (taken, order)
}

pub(crate) extern "system" fn create_allocator(
    _: This,
    kind: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let allocator = Box::new(Allocator {
        object: Object::new(&ALLOCATOR_FUNCTIONS),
        kind,
    });
    object::hand_out(ALLOCATOR, allocator, iid, &ALLOCATOR_IIDS, out)
}

pub(crate) extern "system" fn create_list(
    _: This,
    _nodes: u32,
    kind: u32,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    new_list(kind, allocator, pipeline, iid, out)
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct ListDesc {
    kind: u32,
    flags: u32,
    nodes: u32,
    barrier_batch: u32,
}

pub(crate) extern "system" fn create_list_x(
    _: This,
    desc: *const ListDesc,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "command lists: console command list made");
    new_list(desc.kind, allocator, pipeline, iid, out)
}

fn new_list(
    kind: u32,
    allocator: This,
    pipeline: This,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    tracing::debug!(kind, "command lists: made");
    let list = Box::new(List {
        object: if crate::device::title_device::newer() {
            Object::new(&NEWER_LIST_FUNCTIONS)
        } else {
            Object::new(&LIST_FUNCTIONS)
        },
        kind,
        put: [0; 5],
        reserved: [0; 64],
        graphics_root_headers: [0; 128],
        compute_root_headers: [0; 128],
        pipeline_shadow: [0; 8],
        newer: [0; 256],
        uploads: Default::default(),
        host: crate::host::host().and_then(|h| match h.new_list() {
            Ok(list) => {
                if kind == 2 {
                    list.list.begin(crate::diag::gpu_markers::on());
                } else {
                    list.list.begin_direct(crate::diag::gpu_markers::on());
                }
                Some(list)
            }
            Err(e) => {
                tracing::warn!(error = %e, "command lists: no host command list");
                None
            }
        }),
        state: {
            let mut state = crate::submission::draw::State::default();
            state.begin_effects();
            state.set_pipeline(pipeline);
            std::sync::Mutex::new(state)
        },
        earlier: Vec::new(),
        gate: Vec::new(),
        taken: std::sync::atomic::AtomicBool::new(false),
        worked: std::sync::atomic::AtomicBool::new(false),
        syncs: std::sync::atomic::AtomicU32::new(0),
    });
    object::hand_out(LIST, list, iid, &LIST_IIDS, out)
}

extern "system" fn allocator_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &ALLOCATOR_IIDS).then_some(this);
    object::answer(ALLOCATOR, iid, found, out)
}
extern "system" fn allocator_release(this: This) -> u32 {
    object::release_boxed::<Allocator>(this)
}
extern "system" fn allocator_reset(_: This) -> HRESULT {
    S_OK
}

extern "system" fn list_query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(LIST, iid, object::is(iid, &LIST_IIDS).then_some(this), out)
}
extern "system" fn list_release(this: This) -> u32 {
    object::release_boxed::<List>(this)
}
extern "system" fn list_type(this: This) -> u32 {
    unsafe { (*this.cast::<List>()).kind }
}
extern "system" fn close(this: This) -> HRESULT {
    let _zone = kelvaroq_tracy::zone!("list: close");
    if let Some(host) = host_list(this) {
        host.close();
    }
    S_OK
}
extern "system" fn reset(this: This, allocator: This, pipeline: This) -> HRESULT {
    if allocator.is_null() {
        return E_INVALIDARG;
    }
    kelvaroq_tracy::title_thread_name("title: records lists");
    let _zone = kelvaroq_tracy::zone!("list: reset");
    let uploads = unsafe { &(*this.cast::<List>()).uploads };
    uploads.lock().unwrap_or_else(|e| e.into_inner()).clear();
    {
        let list = unsafe { &mut *this.cast_mut().cast::<List>() };
        list.earlier.clear();
        list.gate.clear();
        list.taken.store(false, std::sync::atomic::Ordering::Relaxed);
        list.worked.store(false, std::sync::atomic::Ordering::Relaxed);
        list.syncs.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    with_state(this, |host, state| {
        host.reset();
        if list_type(this) == 2 {
            host.list.begin(crate::diag::gpu_markers::on());
        } else {
            host.list.begin_direct(crate::diag::gpu_markers::on());
        }
        crate::diag::card_time::own(host, crate::diag::card_time::GUEST_LIST_OPENING);
        state.reset(pipeline);
    });
    S_OK
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Barrier {
    kind: u32,
    flags: u32,
    first: This,
    second: u64,
    last: u64,
}

fn host_barrier(list: &crate::host::HostList, b: &Barrier) -> Option<Barrier> {
    use windows::core::Interface;
    let host = |r: This| -> Option<This> {
        match crate::textures::resource::host_copy_made(r) {
            Some(copy) => Some(if copy.rest().is_some() { copy.texture.as_raw().cast_const().cast() } else { std::ptr::null() }),
            None if crate::textures::resource::buffer_bytes(r).is_none() => Some(std::ptr::null()),
            None => None,
        }
    };
    match b.kind {
        0 => {
            const BEGIN_ONLY: u32 = 1;
            if b.flags & BEGIN_ONLY != 0 {
                return None;
            }
            if crate::textures::resource::host_side(b.first).is_some() {
                let (subresource, before) = (b.second as u32, (b.second >> 32) as u32);
                crate::submission::barriers::title_transition(list, b.first as usize, subresource, before, b.last as u32);
            }
            None
        }
        1 => Some(Barrier {
            first: if b.first.is_null() {
                b.first
            } else {
                host(b.first)?
            },
            second: if b.second == 0 {
                0
            } else {
                host(b.second as This)? as u64
            },
            ..*b
        }),
        2 => Some(Barrier {
            first: if b.first.is_null() {
                b.first
            } else {
                match crate::textures::resource::twin_resource(b.first) {
                    Some(twin) => twin.as_raw().cast_const().cast(),
                    None => host(b.first)?,
                }
            },
            ..*b
        }),
        _ => None,
    }
}

const UAV_BARRIER: Barrier = Barrier {
    kind: 2,
    flags: 0,
    first: std::ptr::null(),
    second: 0,
    last: 0,
};

extern "system" fn barrier(this: This, count: u32, barriers: *const Barrier) -> u32 {
    let _zone = kelvaroq_tracy::zone_fine!("list: barrier");
    if let Some(list) = host_list(this)
        && !barriers.is_null()
    {
        let barriers = unsafe { std::slice::from_raw_parts(barriers, count as usize) };
        let mut host: Vec<Barrier> = barriers
            .iter()
            .filter_map(|b| host_barrier(list, b))
            .collect();
        if barriers.iter().any(|b| {
            b.kind != 1 && !b.first.is_null() && crate::textures::resource::buffer_bytes(b.first).is_some()
        }) {
            host.push(UAV_BARRIER);
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::WaitsForBuffers, 1);
        }
        if !host.is_empty() {
            #[cfg(feature = "diagnostics")]
            crate::submission::barriers::other_barrier(list);
            use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER;
            const _: () = assert!(size_of::<Barrier>() == size_of::<D3D12_RESOURCE_BARRIER>());
            let host = unsafe {
                std::slice::from_raw_parts(
                    host.as_ptr().cast::<D3D12_RESOURCE_BARRIER>(),
                    host.len(),
                )
            };
            list.list.resource_barriers(host);
        }
    }
    0
}

#[cfg_attr(feature = "diagnostics", track_caller)]
pub(crate) fn uses(list: &crate::host::HostList, resource: This, state: u32) {
    let touch = crate::memory::alias_pool::rules::Touch::of_state(state);
    if let Some((copy, _)) = crate::memory::alias_pool::rules::touching(touch, || crate::textures::resource::host_side(resource)) {
        list.uses(resource, &copy, state);
    }
}

const COPY_DEST: u32 = 0x400;
const COPY_SOURCE: u32 = 0x800;

fn buffer_range(buffer: This, offset: u64, len: u64) -> Option<*mut u8> {
    let (data, size) = crate::textures::resource::buffer_bytes(buffer)?;
    let end = offset.checked_add(len)?;
    if end > size {
        tracing::warn!(offset, len, size, "copies: a range reaches outside its buffer");
        return None;
    }
    Some(unsafe { data.add(offset as usize) })
}

fn copy_owned(list: &crate::host::HostList, dst: u64, src: u64, len: u64) -> bool {
    let n = len as usize;
    crate::memory::buffer_objects::destination(dst as usize, n);
    let owned_side = crate::memory::regions::owned(dst as usize, n)
        || crate::memory::regions::owned(src as usize, n)
        || crate::memory::fed_heap::holds(dst, len)
        || crate::memory::fed_heap::holds(src, len)
        || crate::memory::streamed::card_pieces::holds(dst, len)
        || crate::memory::streamed::card_pieces::holds(src, len);
    if len == 0 || !(owned_side || crate::memory::buffer_objects::in_one(src as usize, n)) {
        if len > 0 && (crate::memory::regions::touches_taken(dst as usize, n) || crate::memory::regions::touches_taken(src as usize, n)) {
            crate::memory::regions::refused(crate::memory::regions::Refused::CopyPart, dst as usize, n);
        }
        return false;
    }
    let (Some(from), Some(to), Some(host)) =
        (crate::memory::shadow::find(src, len), crate::memory::shadow::find(dst, len), crate::host::host())
    else {
        if !owned_side {
            return false;
        }
        crate::memory::regions::refused(crate::memory::regions::Refused::Copy, dst as usize, n);
        return true;
    };
    if from.left(src) < len || to.left(dst) < len {
        if !owned_side {
            return false;
        }
        crate::memory::regions::refused(crate::memory::regions::Refused::Copy, dst as usize, n);
        return true;
    }
    from.refresh(list, src, len, crate::diag::refresh_asks::Ask::sized(crate::diag::refresh_asks::Who::CopySource, len));
    to.refresh(list, dst, len, crate::diag::refresh_asks::Ask::sized(crate::diag::refresh_asks::Who::CopyDest, len));
    to.gpu_writes(list, dst, len);
    list.copies_into(&to.buffer);
    let (at, into) = (from.offset(src), to.offset(dst));
    #[cfg(feature = "diagnostics")]
    if owned_side {
        crate::memory::regions::on_card(dst as usize, src as usize, n);
        list.note_op(|| format!("title copy {src:#x} -> {dst:#x} ({len:#x} bytes) on the card, memory the GPU owns"));
    } else {
        list.note_op(|| format!("title copy {src:#x} -> {dst:#x} ({len:#x} bytes) on the card, from a buffer object's copy"));
    }
    crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyBefore);
    if std::sync::Arc::ptr_eq(&from, &to) {
        use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE};
        let Some(through) = host.uav_buffer(crate::memory::host_pools::Pool::Bind, len) else {
            crate::memory::regions::refused(crate::memory::regions::Refused::Copy, dst as usize, n);
            return true;
        };
        list.list.copy_buffer(&through, 0, &from.buffer, at, len);
        list.list.transition_buffer(&through, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE);
        crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyBetween);
        list.list.copy_buffer(&to.buffer, into, &through, 0, len);
        list.keep(&through);
    } else {
        use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST};
        list.list.copy_buffer(&to.buffer, into, &from.buffer, at, len);
        list.list.transition_buffer(&to.buffer, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON);
    }
    crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyAfter);
    true
}

extern "system" fn copy_buffer_region(
    this: This,
    dst: This,
    dst_offset: u64,
    src: This,
    src_offset: u64,
    len: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: copy buffer region");
    if let Some(list) = host_list(this)
        && let Some(to) = buffer_range(dst, dst_offset, len)
        && let Some(from) = buffer_range(src, src_offset, len)
        && !crate::raytracing::structures::size_copied(list, to as usize, from as usize, len)
        && !copy_owned(list, to as u64, from as u64, len)
    {
        list.defer_copy(to, from, len as usize, crate::host::StepFrom::CopyRegion);
    }
}

fn unlike(dst: This, src: This) -> bool {
    let unlike = crate::textures::resource::stands_in(dst) != crate::textures::resource::stands_in(src);
    if unlike {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(?dst, ?src, "copies: a copy between a stand-in target and title-format texels skipped (said once)")
        });
    }
    unlike
}

extern "system" fn copy_resource(this: This, dst: This, src: This) {
    let _zone = kelvaroq_tracy::zone_fine!("list: copy resource");
    let Some(list) = host_list(this) else {
        return;
    };
    if let (Some(to), Some(from)) = (
        crate::textures::resource::host_resource(dst),
        crate::textures::resource::host_resource(src),
    ) {
        if unlike(dst, src) {
            return;
        }
        #[cfg(feature = "diagnostics")]
        if crate::textures::host_copies::title_written(from) {
            crate::textures::host_copies::used(src);
        }
        uses(list, dst, COPY_DEST);
        uses(list, src, COPY_SOURCE);
        crate::textures::host_copies::host_written(dst);
        #[cfg(feature = "diagnostics")]
        list.note_op(|| format!("copy resource {src:?} to {dst:?}"));
        list.list.guard_sensitive([windows::core::Interface::as_raw(to)]);
        let (to, from) = (to.clone(), from.clone());
        list.list.call(move |l| unsafe { l.CopyResource(&to, &from) });
    } else if let (Some((to, a)), Some((from, b))) = (
        crate::textures::resource::buffer_bytes(dst),
        crate::textures::resource::buffer_bytes(src),
    ) && !copy_owned(list, to as u64, from as u64, a.min(b))
    {
        list.defer_copy(to, from, a.min(b) as usize, crate::host::StepFrom::CopyResource);
    }
}

extern "system" fn copy_resource_x(this: This, dst: This, src: This, _flags: u32) {
    copy_resource(this, dst, src);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct CopyLocation {
    resource: This,
    kind: u32,
    footprint: crate::textures::resource::PlacedFootprint,
}

extern "system" fn copy_texture_region(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: copy texture region");
    use windows::Win32::Graphics::Direct3D12::{D3D12_BOX, D3D12_TEXTURE_COPY_LOCATION};
    use windows::core::Interface;
    const FOOTPRINT: u32 = 1;
    let (Some(list), Some(&dst), Some(&src)) = (host_list(this), unsafe { dst.as_ref() }, unsafe {
        src.as_ref()
    }) else {
        return;
    };
    let Some(to) = crate::textures::resource::host_resource(dst.resource) else {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let made = read_back(list, dst, x, y, z, src, source_box);
        if n <= 16 || n.is_multiple_of(4096) || made.is_err() {
            static REFUSED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if made.is_err() && REFUSED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 16 {
                return;
            }
            let source = crate::textures::resource::host_resource(src.resource).map(|r| {
                let d = unsafe { r.GetDesc() };
                format!("{}x{} f{} mips {}", d.Width, d.Height, d.Format.0, d.MipLevels)
            });
            tracing::debug!(
                copies = n,
                made = ?made,
                source = ?source,
                source_kind = src.kind,
                destination_kind = dst.kind,
                destination_offset = dst.footprint.offset,
                destination_bytes = ?dst.footprint.bytes(),
                "copies: a texture to buffer copy (a read back)"
            );
        }
        return;
    };
    if unlike(dst.resource, src.resource) {
        return;
    }
    let mut from = src;
    let _upload;
    #[cfg(feature = "diagnostics")]
    let mut read = None;
    if src.kind == FOOTPRINT {
        let (Some(host), Some(bytes)) = (crate::host::host(), src.footprint.bytes()) else {
            return;
        };
        let Some(data) = buffer_range(src.resource, src.footprint.offset, bytes) else {
            return;
        };
        let (buffer, offset) = if crate::memory::regions::owned(data as usize, bytes as usize) {
            let Some(placed) = owned_footprint_source(list, host, data as u64, bytes) else {
                return;
            };
            placed
        } else {
            let Some(source) = list.footprint_source(host, bytes, src.footprint.row_pitch()) else {
                return;
            };
            list.defer_fill(source.data, data, bytes as usize, crate::host::StepFrom::FillFootprint);
            (source.buffer, source.offset)
        };
        from.resource = buffer.as_raw().cast_const().cast();
        from.footprint.offset = offset;
        #[cfg(feature = "diagnostics")]
        {
            read = Some((unsafe { buffer.GetGPUVirtualAddress() } + offset, bytes));
        }
        _upload = buffer;
    } else {
        let Some(texture) = crate::textures::resource::host_resource(src.resource) else {
            return;
        };
        #[cfg(feature = "diagnostics")]
        if crate::textures::host_copies::title_written(texture) {
            crate::textures::host_copies::used(src.resource);
        }
        uses(list, src.resource, COPY_SOURCE);
        from.resource = texture.as_raw().cast_const().cast();
    }
    uses(list, dst.resource, COPY_DEST);
    crate::textures::host_copies::host_written(dst.resource);
    let mut to_location = dst;
    to_location.resource = to.as_raw().cast_const().cast();
    let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
    #[cfg(feature = "diagnostics")]
    {
        let text = || {
            let (d, b) = unsafe { (to.GetDesc(), host_box.map(|b| *b)) };
            format!(
                "copy to {:?} {}x{} f{} sub/kind {} at {x},{y},{z} from {:?} kind {} footprint {:?} box {b:?}",
                dst.resource,
                d.Width,
                d.Height,
                d.Format.0,
                dst.kind,
                src.resource,
                src.kind,
                (src.kind == FOOTPRINT).then_some(src.footprint)
            )
        };
        match read {
            Some(range) => list.note_read(text, range),
            None => list.note_op(text),
        }
    }
    const _: () = assert!(size_of::<CopyLocation>() == size_of::<D3D12_TEXTURE_COPY_LOCATION>());
    unsafe { list.list.copy_texture((&raw const to_location).cast(), [x, y, z], (&raw const from).cast(), host_box) };
}

fn owned_footprint_source(
    list: &crate::host::HostList,
    host: &crate::host::Host,
    data: u64,
    bytes: u64,
) -> Option<(windows::Win32::Graphics::Direct3D12::ID3D12Resource, u64)> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT,
    };
    let Some(shadow) = crate::memory::shadow::find(data, bytes).filter(|s| s.left(data) >= bytes) else {
        crate::memory::regions::refused(crate::memory::regions::Refused::Copy, data as usize, bytes as usize);
        return None;
    };
    shadow.refresh(list, data, bytes, crate::diag::refresh_asks::Ask::sized(crate::diag::refresh_asks::Who::CopySource, bytes));
    #[cfg(feature = "diagnostics")]
    crate::memory::regions::on_card(0, data as usize, bytes as usize);
    let at = shadow.offset(data);
    crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyBefore);
    if at.is_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT)) {
        return Some((shadow.buffer.clone(), at));
    }
    let Some(through) = host.uav_buffer(crate::memory::host_pools::Pool::Bind, bytes) else {
        crate::memory::regions::refused(crate::memory::regions::Refused::Copy, data as usize, bytes as usize);
        return None;
    };
    list.list.copy_buffer(&through, 0, &shadow.buffer, at, bytes);
    list.list.transition_buffer(&through, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE);
    list.keep(&through);
    Some((through, 0))
}

#[allow(clippy::too_many_arguments)]
fn read_back(
    list: &crate::host::HostList,
    dst: CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: CopyLocation,
    source_box: *const [u32; 6],
) -> Result<(), &'static str> {
    use windows::Win32::Graphics::Direct3D12::D3D12_BOX;
    use windows::core::Interface;
    const FOOTPRINT: u32 = 1;
    if dst.kind != FOOTPRINT || src.kind == FOOTPRINT {
        return Err("not a texture subresource into a placed footprint");
    }
    if (x, y, z) != (0, 0, 0) {
        return Err("a destination corner other than the footprint's");
    }
    let host = crate::host::host().ok_or("no host")?;
    let (footprint, [size, row, rows, pitch]) = dst.footprint.host_rows().ok_or("an unknown format")?;
    let bytes = pitch * (rows - 1) + row;
    let data = buffer_range(dst.resource, dst.footprint.offset, bytes).ok_or("a destination outside its buffer")?;
    crate::memory::buffer_objects::destination(data as usize, bytes as usize);
    let texture = crate::textures::resource::host_resource(src.resource).ok_or("no host texture")?;
    let owned = if crate::memory::regions::owned(data as usize, bytes as usize) {
        use windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT;
        let mut title = dst.footprint;
        title.offset = 0;
        let copy = crate::memory::shadow::find(data as u64, bytes).filter(|s| s.left(data as u64) >= bytes);
        let Some(copy) = copy.filter(|c| {
            title == footprint && c.offset(data as u64).is_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT))
        }) else {
            crate::memory::regions::refused(crate::memory::regions::Refused::ReadBack, data as usize, bytes as usize);
            return Err("into memory the GPU owns, with rows or an offset the host cannot copy to");
        };
        copy.refresh(list, data as u64, bytes, crate::diag::refresh_asks::Ask::sized(crate::diag::refresh_asks::Who::CopyDest, bytes as u64));
        copy.gpu_writes(list, data as u64, bytes);
        list.copies_into(&copy.buffer);
        #[cfg(feature = "diagnostics")]
        crate::memory::regions::on_card(data as usize, 0, bytes as usize);
        title.offset = copy.offset(data as u64);
        Some((copy.buffer.clone(), title))
    } else {
        None
    };
    if let Some((buffer, placed)) = owned {
        #[cfg(feature = "diagnostics")]
        if crate::textures::host_copies::title_written(texture) {
            crate::textures::host_copies::used(src.resource);
        }
        uses(list, src.resource, COPY_SOURCE);
        let mut from = src;
        from.resource = texture.as_raw().cast_const().cast();
        let mut to = dst;
        to.resource = buffer.as_raw().cast_const().cast();
        to.footprint = placed;
        let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
        crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyBefore);
        unsafe { list.list.copy_texture((&raw const to).cast(), [0, 0, 0], (&raw const from).cast(), host_box) };
        crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyAfter);
        crate::host::read_back_ring::into_owned();
        return Ok(());
    }
    let (buffer, slot) = crate::host::read_back_ring::destination(host, size).ok_or("no read-back buffer")?;
    #[cfg(feature = "diagnostics")]
    if crate::textures::host_copies::title_written(texture) {
        crate::textures::host_copies::used(src.resource);
    }
    uses(list, src.resource, COPY_SOURCE);
    let mut from = src;
    from.resource = texture.as_raw().cast_const().cast();
    let mut to = dst;
    to.resource = buffer.as_raw().cast_const().cast();
    to.footprint = footprint;
    to.footprint.offset = slot.as_ref().map_or(0, crate::host::read_back_ring::Slot::offset);
    let host_box = (!source_box.is_null()).then(|| source_box.cast::<D3D12_BOX>());
    #[cfg(feature = "diagnostics")]
    list.note_op(|| {
        format!(
            "read back of {:?} sub {} into buffer {:?}+{:#x}: {rows} rows of {row} bytes",
            src.resource, src.footprint.offset as u32, dst.resource, dst.footprint.offset
        )
    });
    unsafe { list.list.copy_texture((&raw const to).cast(), [0, 0, 0], (&raw const from).cast(), host_box) };
    list.defer_read_back(crate::host::read_back_ring::Rows::new(buffer, slot, data, [row as usize, rows as usize, pitch as usize]));
    Ok(())
}

pub(crate) fn copy_into_block(
    this: This,
    source: &crate::memory::copy_back::source::Source,
    subresource: u32,
    buffer: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    footprint: windows::Win32::Graphics::Direct3D12::D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    pending: Option<crate::memory::copy_back::item::Pending>,
) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    let Some(list) = host_list(this) else { return false };
    let Some((resource, copy)) = source.resolve() else {
        if source.aliased() {
            tracing::warn!(item = ?pending.as_ref().map(|p| p.id()), "readback item alias no longer available");
        }
        return false;
    };
    let texture = &copy.texture;
    #[cfg(feature = "diagnostics")]
    if crate::textures::host_copies::title_written(texture) {
        crate::textures::host_copies::used(resource);
    }
    let (bracket, order) = if copy.rest().is_none() {
        let layout = list.layout_here(&copy, subresource);
        if source.aliased() && layout == crate::submission::barriers::LAYOUT_UNDEFINED {
            tracing::warn!(subresource, "readback item alias has no defined contents");
            return false;
        }
        let bracket = block_copy_bracket(texture, subresource, layout, readback_bracket());
        let order = readback_order::for_layout(layout);
        block_copy_said(texture, subresource, layout, bracket.is_some());
        if let Some(item) = &pending {
            use crate::presentation::framegen::dlssfg;
            let recent = crate::memory::copy_back::origin::recent(&copy);
            tracing::info!(
                item = item.id(),
                frame = crate::submission::queue::presented(),
                list = list.id(),
                fsr_colour = ?recent.colour,
                fsr_output = ?recent.output,
                base_present = ?recent.base,
                generator = ?dlssfg::running(),
                generated = dlssfg::generated_each(),
                via_alias = source.aliased(),
                subresource,
                layout,
                shared = copy.shared(),
                alias = copy.reads_through(),
                bracketed = bracket.is_some(),
                ordered = order.is_some(),
                "readback item recorded"
            );
        }
        (bracket, order)
    } else {
        (None, None)
    };
    list.uses(resource, &copy, COPY_SOURCE);
    if let Some([there, _]) = &bracket {
        list.list.barriers(&[], std::slice::from_ref(there));
    } else if let Some([before, _]) = &order {
        list.list.barriers(std::slice::from_ref(before), &[]);
    }
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("copy of {resource:?} sub {subresource} into a readback item's block"));
    unsafe {
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
        };
        list.list.copy_texture(&to, [0, 0, 0], &from, None);
    }
    if let Some([_, back]) = &bracket {
        list.list.barriers(&[], std::slice::from_ref(back));
    } else if let Some([_, after]) = &order {
        list.list.barriers(std::slice::from_ref(after), &[]);
    }
    if let Some(item) = pending {
        list.defer_texture_backs(vec![crate::memory::copy_back::Back::Item(item)]);
    }
    list.keep(buffer);
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bracket {
    Off,
    Drawn,
    Unreadable,
}

pub(crate) fn block_copy_bracket(
    texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    sub: u32,
    layout: u32,
    bracket: Bracket,
) -> Option<[crate::submission::barriers::TextureBarrier; 2]> {
    use crate::submission::barriers::{
        ACCESS_COPY_SOURCE, LAYOUT_RENDER_TARGET, LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS, around, layout_permits,
    };
    let taken = match bracket {
        Bracket::Off => false,
        Bracket::Drawn => matches!(layout, LAYOUT_RENDER_TARGET | LAYOUT_UNORDERED_ACCESS),
        Bracket::Unreadable => layout != LAYOUT_UNDEFINED && !layout_permits(layout, ACCESS_COPY_SOURCE),
    };
    taken.then(|| around(texture, [sub, 0, 0, 0, 0, 0], layout, ACCESS_COPY_SOURCE))
}

fn readback_bracket() -> Bracket {
    static ON: std::sync::OnceLock<Bracket> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("KELVAROQ_READBACK_BRACKET").ok();
        let bracket = bracket_of(value.as_deref());
        tracing::info!(
            "readback items: {} (KELVAROQ_READBACK_BRACKET{})",
            match bracket {
                Bracket::Off => "the title's copy reads its texture in whatever layout it stands",
                Bracket::Drawn => "the title's copy takes its texture out of a render target's or unordered access's layout only",
                Bracket::Unreadable => "the title's copy takes its texture out of any layout a copy may not read, and back",
            },
            value.map(|v| format!("={v}")).unwrap_or_default()
        );
        bracket
    })
}

fn bracket_of(value: Option<&str>) -> Bracket {
    match value.map(str::trim) {
        Some("0") => Bracket::Off,
        Some("drawn") => Bracket::Drawn,
        _ => Bracket::Unreadable,
    }
}

fn block_copy_said(texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource, sub: u32, layout: u32, bracketed: bool) {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static SAID: [AtomicBool; 33] = [const { AtomicBool::new(false) }; 33];
    if SAID[(layout as usize).min(32)].swap(true, Relaxed) {
        return;
    }
    let d = unsafe { texture.GetDesc() };
    tracing::info!(
        "readback items: a copy out of a texture standing in layout {}: {} ({}x{} f{} flags {:#x}, subresource {sub}; \
         said once per layout)",
        if layout == crate::submission::barriers::LAYOUT_UNDEFINED { "UNDEFINED".to_owned() } else { layout.to_string() },
        if bracketed { "taken into COPY_SOURCE and back" } else { "read where it stands" },
        d.Width,
        d.Height,
        d.Format.0,
        d.Flags.0
    );
}

#[allow(clippy::too_many_arguments)]
extern "system" fn copy_texture_region_x(
    this: This,
    dst: *const CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const CopyLocation,
    source_box: *const [u32; 6],
    _flags: u32,
) {
    copy_texture_region(this, dst, x, y, z, src, source_box);
}

extern "system" fn resolve(
    this: This,
    dst: This,
    dst_sub: u32,
    src: This,
    src_sub: u32,
    format: u32,
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: resolve");
    if let Some(list) = host_list(this)
        && let (Some(to), Some(from)) = (
            crate::textures::resource::host_resource(dst),
            crate::textures::resource::host_resource(src),
        )
    {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Direct3D12::{
            D3D12_RESOLVE_MODE_AVERAGE, ID3D12GraphicsCommandList1,
        };
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
        use windows::core::Interface;
        const RESOLVE_DEST: u32 = 0x1000;
        const RESOLVE_SOURCE: u32 = 0x2000;
        if unlike(dst, src) {
            return;
        }
        list.list.guard_sensitive([to.as_raw()]);
        let _native = list.list.native_section();
        uses(list, dst, RESOLVE_DEST);
        uses(list, src, RESOLVE_SOURCE);
        crate::textures::host_copies::host_written(dst);
        #[cfg(feature = "diagnostics")]
        list.note_op(|| format!("resolve {src:?} to {dst:?} format {format}"));
        unsafe {
            let (a, b) = (to.GetDesc(), from.GetDesc());
            let format = if crate::textures::resource::stands_in(dst) { a.Format } else { DXGI_FORMAT(format as i32) };
            if (a.Width, a.Height) == (b.Width, b.Height) {
                list.list
                    .ResolveSubresource(to, dst_sub, from, src_sub, format);
            } else if let Ok(list1) = list.list.cast::<ID3D12GraphicsCommandList1>() {
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: a.Width.min(b.Width) as i32,
                    bottom: a.Height.min(b.Height) as i32,
                };
                list1.ResolveSubresourceRegion(
                    to,
                    dst_sub,
                    0,
                    0,
                    from,
                    src_sub,
                    Some(&rect),
                    format,
                    D3D12_RESOLVE_MODE_AVERAGE,
                );
            }
        }
    }
}

#[repr(C)]
pub(crate) struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

extern "system" fn clear_rtv(
    this: This,
    handle: u64,
    color: *const [f32; 4],
    count: u32,
    rects: *const Rect,
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: clear");
    let (Some(list), Some(record)) = (host_list(this), crate::submission::descriptor::rtv_record(handle))
    else {
        return;
    };
    let (Some(texture), Some(_)) = (
        crate::textures::resource::host_resource(record.resource),
        crate::host::host(),
    ) else {
        return;
    };
    let Some(color) = (unsafe { color.as_ref() }) else {
        return;
    };
    let rects = (count > 0 && !rects.is_null()).then(|| {
        unsafe { std::slice::from_raw_parts(rects.cast(), count as usize) }
    });
    #[cfg(feature = "diagnostics")]
    crate::diag::capture::op(std::ptr::from_ref(list) as usize, || {
        let d = unsafe { texture.GetDesc() };
        format!(
            "clear colour of {:#x} {}x{} f{} to {color:?}, {count} rectangles",
            record.resource as usize, d.Width, d.Height, d.Format.0
        )
    });
    #[cfg(feature = "diagnostics")]
    crate::diag::pass_recorder::clear(list, record.resource as usize, || format!("colour to {color:?}, {count} rectangles"));
    const RENDER_TARGET: u32 = 0x4;
    list.list.guard_sensitive([windows::core::Interface::as_raw(texture)]);
    uses(list, record.resource, RENDER_TARGET);
    let (texture, desc, color) = (texture.clone(), record.desc(), *color);
    let rects: Option<Vec<windows::Win32::Foundation::RECT>> = rects.map(<[_]>::to_vec);
    list.list.call(move |l| {
        let Some(host) = crate::host::host() else { return };
        let rtv = host.rtv(0, Some(&texture), desc.as_ref());
        unsafe { l.ClearRenderTargetView(rtv, &color, rects.as_deref()) };
    });
}

extern "system" fn clear_dsv(
    this: This,
    handle: u64,
    flags: u32,
    depth: f32,
    stencil: u8,
    count: u32,
    rects: *const Rect,
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: clear");
    use windows::Win32::Graphics::Direct3D12::D3D12_CLEAR_FLAGS;
    let (Some(list), Some(record)) = (host_list(this), crate::submission::descriptor::dsv_record(handle))
    else {
        return;
    };
    let (Some(texture), Some(_)) = (
        crate::textures::resource::host_resource(record.resource),
        crate::host::host(),
    ) else {
        return;
    };
    let rects = (count > 0 && !rects.is_null()).then(|| {
        unsafe { std::slice::from_raw_parts(rects.cast(), count as usize) }
    });
    #[cfg(feature = "diagnostics")]
    crate::diag::capture::op(std::ptr::from_ref(list) as usize, || {
        let d = unsafe { texture.GetDesc() };
        format!(
            "clear depth of {:#x} {}x{} f{} flags {flags:#x} to {depth} stencil {stencil}, {count} rectangles",
            record.resource as usize, d.Width, d.Height, d.Format.0
        )
    });
    #[cfg(feature = "diagnostics")]
    crate::diag::pass_recorder::clear(list, record.resource as usize, || {
        format!("depth flags {flags:#x} to {depth} stencil {stencil}, {count} rectangles")
    });
    const DEPTH_WRITE: u32 = 0x10;
    uses(list, record.resource, DEPTH_WRITE);
    if crate::textures::resource::depth_and_unordered(record.resource) {
        crate::textures::resource::DEPTH_UNORDERED[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    list.list.guard_sensitive([windows::core::Interface::as_raw(texture)]);
    let (texture, desc) = (texture.clone(), record.depth_desc());
    let rects: Option<Vec<windows::Win32::Foundation::RECT>> = rects.map(<[_]>::to_vec);
    list.list.call(move |l| {
        let Some(host) = crate::host::host() else { return };
        let dsv = host.dsv(&texture, desc.as_ref());
        unsafe { l.ClearDepthStencilView(dsv, D3D12_CLEAR_FLAGS(flags as i32 & 3), depth, stencil, rects.as_deref()) };
    });
}

extern "system" fn copy_memory(this: This, dst: u64, src: u64, len: u64, _flags: u32) {
    let _zone = kelvaroq_tracy::zone_fine!("list: copy memory");
    if let Some(list) = host_list(this)
        && dst != 0
        && src != 0
        && !copy_owned(list, dst, src, len)
    {
        let len = len as usize;
        list.defer(move || {
            if crate::textures::host_copies::committed(src as *const u8, len)
                && crate::textures::host_copies::committed(dst as *const u8, len)
            {
                unsafe { std::ptr::copy(src as *const u8, dst as *mut u8, len) };
            }
        });
    }
}

extern "system" fn driver_hint(_: This, _feature: u64, _value: u64) -> u64 {
    0
}

#[cfg(feature = "diagnostics")]
static DISPATCH_X: std::sync::Mutex<std::collections::BTreeMap<u32, u64>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

#[cfg(feature = "diagnostics")]
static DISPATCH_X_RUN: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
pub(crate) fn note_dispatch_x(threads: u64, groups: u64) {
    DISPATCH_X_RUN[0].fetch_add(threads, std::sync::atomic::Ordering::Relaxed);
    DISPATCH_X_RUN[1].fetch_add(groups, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn dispatch_x_line(frames: f64) {
    let by = std::mem::take(&mut *DISPATCH_X.lock().unwrap_or_else(|e| e.into_inner()));
    let by: Vec<String> = by.iter().map(|(flags, n)| format!("{flags:#x}: {:.1}", *n as f64 / frames)).collect();
    let [threads, groups] =
        [0, 1].map(|k| DISPATCH_X_RUN[k].swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "  DispatchX calls per frame by their flags: [{}]; those with bit 5 (x y z count threads) that ran asked for \
         {threads:.1} threads and {groups:.1} groups were dispatched (each count divided by the program's group size, \
         rounded up)",
        by.join(", ")
    );
}

const USE_THREAD_DIMENSIONS: u32 = 1 << 5;

extern "system" fn dispatch_x(this: This, x: u32, y: u32, z: u32, flags: u32) {
    let _zone = kelvaroq_tracy::zone_fine!("list: dispatch");
    #[cfg(feature = "diagnostics")]
    {
        *DISPATCH_X.lock().unwrap_or_else(|e| e.into_inner()).entry(flags).or_default() += 1;
    }
    state::dispatch_x(this, x, y, z, flags & USE_THREAD_DIMENSIONS != 0);
}

extern "system" fn begin_query(this: This, heap: This, kind: u32, index: u32) {
    if let Some(host) = host_list(this) {
        crate::submission::query::begin(host, heap, kind, index);
    }
}

extern "system" fn end_query(this: This, heap: This, kind: u32, index: u32) {
    if let Some(host) = host_list(this) {
        crate::submission::query::end(host, heap, kind, index);
    }
}

extern "system" fn resolve_queries(
    this: This,
    heap: This,
    kind: u32,
    first: u32,
    count: u32,
    buffer: This,
    offset: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: resolve queries");
    use crate::submission::query::{BINARY_OCCLUSION as BINARY, OCCLUSION, PIPELINE_STATISTICS, TIMESTAMP};
    let Some((data, size)) = crate::textures::resource::buffer_bytes(buffer) else {
        return;
    };
    if let Some((answers, at)) = crate::submission::query::resolved(heap, kind, first, count) {
        if offset + at.len() as u64 * 8 > size {
            return;
        }
        if let Some(list) = host_list(this) {
            list.queries().hold(answers);
        }
        for (i, &from) in at.iter().enumerate() {
            let to = unsafe { data.add((offset + i as u64 * 8) as usize) };
            defer_write(this, to as u64, Written::Answer(from), 8);
        }
        return;
    }
    let (what, bytes) = match kind {
        OCCLUSION => (Written::Value(1 << 20), 8),
        BINARY => (Written::Value(1), 8),
        TIMESTAMP => (Written::GpuTimestamp, 8),
        PIPELINE_STATISTICS => (Written::Value(0), 88),
        _ => (Written::Value(0), 16),
    };
    if offset + u64::from(count) * bytes > size {
        return;
    }
    for i in 0..u64::from(count) {
        for piece in 0..bytes / 8 {
            let at = unsafe { data.add((offset + i * bytes + piece * 8) as usize) };
            let what = if piece == 0 { what } else { Written::Value(0) };
            defer_write(this, at as u64, what, 8);
        }
    }
}

static ALLOCATOR_FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<ALLOCATOR, 24>());
    f[0] = allocator_query as *const ();
    f[2] = allocator_release as *const ();
    f[7] = object::parent_device as *const ();
    f[8] = allocator_reset as *const ();
    f[9] = object::ignore as *const ();
    Table(f)
};

extern "system" fn set_pipeline(this: This, pipeline: This) {
    let _zone = kelvaroq_tracy::zone_fine!("list: set pipeline");
    crate::pipeline::bound(pipeline);
    with_state(this, |_, state| state.set_pipeline(pipeline));
}

extern "system" fn sync_cache(this: This, flags: u32, control: u32, _address: u64, _size: u64) {
    #[cfg(feature = "diagnostics")]
    if let Some(list) = host_list(this) {
        crate::submission::barriers::sync_seen(list, true, flags, control, "nothing recorded");
    }
    let _ = (this, flags, control);
}

extern "system" fn sync_wait(this: This, flags: u32, control: u32, _address: u64, _size: u64) {
    if !this.is_null() {
        unsafe { &*this.cast::<List>() }.syncs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(list) = host_list(this) {
        #[cfg(feature = "diagnostics")]
        crate::submission::barriers::sync_seen(list, false, flags, control, "a global barrier ALL>ALL access COMMON>COMMON");
        crate::submission::barriers::sync_wait(list);
        #[cfg(feature = "diagnostics")]
        crate::submission::barriers::title_ordered_indirect(list);
    }
    let _ = (this, flags, control);
}

extern "system" fn reset_x(this: This, allocator: This, pipeline: This, _flags: u32) -> HRESULT {
    reset(this, allocator, pipeline)
}

extern "system" fn allocate_upload(this: This, size: u32, alignment: u32) -> *mut u8 {
    let _zone = kelvaroq_tracy::zone_fine!("list: allocate upload");
    let (size, align) = (u64::from(size), (alignment as usize).max(16));
    let Some(len) = usize::try_from(size).ok().and_then(|s| s.checked_add(align)) else {
        return std::ptr::null_mut();
    };
    if this.is_null() || !align.is_power_of_two() {
        return std::ptr::null_mut();
    }
    let mut block = vec![0u8; len];
    let start = block.as_mut_ptr();
    let at = unsafe { start.add(start.align_offset(align)) };
    let uploads = unsafe { &(*this.cast::<List>()).uploads };
    uploads.lock().unwrap_or_else(|e| e.into_inner()).push(block);
    with_state(this, |_, s| s.upload_block(at as u64, size));
    at
}

extern "system" fn ignored_state(_: This) {}

mod state {
    use super::{This, with_state};
    use crate::submission::draw::{IndexView, VertexView};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

    fn items<'a, T>(items: *const T, count: u32) -> &'a [T] {
        if items.is_null() || count == 0 {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(items, count as usize) }
    }

    pub(super) extern "system" fn topology(this: This, topology: u32) {
        with_state(this, |list, s| s.set_topology(list, topology));
    }
    pub(super) extern "system" fn viewports(
        this: This,
        count: u32,
        viewports: *const D3D12_VIEWPORT,
    ) {
        with_state(this, |list, s| s.set_viewports(list, items(viewports, count)));
    }
    pub(super) extern "system" fn scissors(this: This, count: u32, rects: *const RECT) {
        with_state(this, |list, s| s.set_scissors(list, items(rects, count)));
    }
    pub(super) extern "system" fn blend_factor(this: This, factor: *const [f32; 4]) {
        with_state(this, |list, s| {
            s.set_blend_factor(list, unsafe { factor.as_ref() })
        });
    }
    pub(super) extern "system" fn stencil_ref(this: This, reference: u32) {
        with_state(this, |list, s| s.set_stencil_ref(list, reference));
    }
    pub(super) extern "system" fn depth_bounds(this: This, min: f32, max: f32) {
        with_state(this, |list, s| s.set_depth_bounds(list, min, max));
    }
    pub(super) extern "system" fn quad_mask(this: This, mask: u64) {
        with_state(this, |_, s| s.set_quad_mask(mask));
    }
    pub(super) extern "system" fn heaps(this: This, count: u32, heaps: *const This) {
        with_state(this, |_, s| s.set_heaps(items(heaps, count)));
    }
    pub(super) extern "system" fn compute_table(this: This, slot: u32, handle: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: table");
        with_state(this, |_, s| s.set_table(true, slot, handle));
    }
    pub(super) extern "system" fn graphics_table(this: This, slot: u32, handle: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: table");
        with_state(this, |_, s| s.set_table(false, slot, handle));
    }
    pub(super) extern "system" fn compute_constant(this: This, slot: u32, value: u32, offset: u32) {
        with_state(this, |_, s| s.set_constants(true, slot, &[value], offset));
    }
    pub(super) extern "system" fn graphics_constant(
        this: This,
        slot: u32,
        value: u32,
        offset: u32,
    ) {
        with_state(this, |_, s| s.set_constants(false, slot, &[value], offset));
    }
    pub(super) extern "system" fn compute_constants(
        this: This,
        slot: u32,
        count: u32,
        values: *const u32,
        offset: u32,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: constants");
        with_state(this, |_, s| {
            s.set_constants(true, slot, items(values, count), offset)
        });
    }
    pub(super) extern "system" fn graphics_constants(
        this: This,
        slot: u32,
        count: u32,
        values: *const u32,
        offset: u32,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: constants");
        with_state(this, |_, s| {
            s.set_constants(false, slot, items(values, count), offset)
        });
    }
    pub(super) extern "system" fn compute_view(this: This, slot: u32, address: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: root view");
        #[cfg(feature = "diagnostics")]
        crate::diag::title_writers::record_root_view_bind(true, slot, address, false);
        with_state(this, |_, s| s.set_view(true, slot, address, 0));
    }
    pub(super) extern "system" fn graphics_view(this: This, slot: u32, address: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: root view");
        #[cfg(feature = "diagnostics")]
        crate::diag::title_writers::record_root_view_bind(false, slot, address, false);
        with_state(this, |_, s| s.set_view(false, slot, address, 0));
    }
    fn root_size(compute: bool, uav: bool, slot: u32, address: u64) -> u64 {
        let size = crate::device::root_size::bound(compute, uav, slot, address);
        #[cfg(feature = "diagnostics")]
        {
            let sizeless = crate::device::root_size::is_hooked() && address != 0 && size.is_none();
            crate::diag::title_writers::record_root_view_bind(compute, slot, address, sizeless);
        }
        size.unwrap_or(0)
    }
    pub(super) extern "system" fn compute_srv(this: This, slot: u32, address: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: root view");
        let size = root_size(true, false, slot, address);
        with_state(this, |_, s| s.set_view(true, slot, address, size));
    }
    pub(super) extern "system" fn graphics_srv(this: This, slot: u32, address: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: root view");
        let size = root_size(false, false, slot, address);
        with_state(this, |_, s| s.set_view(false, slot, address, size));
    }
    pub(super) extern "system" fn compute_uav(this: This, slot: u32, address: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: root view");
        let size = root_size(true, true, slot, address);
        with_state(this, |_, s| s.set_view(true, slot, address, size));
    }
    pub(super) extern "system" fn graphics_uav(this: This, slot: u32, address: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("list: root view");
        let size = root_size(false, true, slot, address);
        with_state(this, |_, s| s.set_view(false, slot, address, size));
    }
    pub(super) extern "system" fn index_buffer(this: This, view: *const IndexView) {
        let _zone = kelvaroq_tracy::zone_fine!("list: index buffer");
        with_state(this, |_, s| s.set_index_buffer(unsafe { view.as_ref() }));
    }
    pub(super) extern "system" fn vertex_buffers(
        this: This,
        start: u32,
        count: u32,
        views: *const VertexView,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: vertex buffers");
        with_state(this, |_, s| {
            if views.is_null() {
                s.clear_vertex_buffers(start, count);
            } else {
                s.set_vertex_buffers(start, items(views, count));
            }
        });
    }
    pub(super) extern "system" fn targets(
        this: This,
        count: u32,
        handles: *const u64,
        one_range: i32,
        depth: *const u64,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: targets");
        let mut fixed = [0u64; 8];
        let more: Vec<u64>;
        let handles: &[u64] = if one_range != 0 && !handles.is_null() {
            let first = unsafe { *handles };
            match fixed.get_mut(..count as usize) {
                Some(fixed) => {
                    for (i, h) in fixed.iter_mut().enumerate() {
                        *h = first + 128 * i as u64;
                    }
                    fixed
                }
                None => {
                    more = (0..u64::from(count)).map(|i| first + 128 * i).collect();
                    &more
                }
            }
        } else {
            let given = items(handles, count);
            match fixed.get_mut(..given.len()) {
                Some(fixed) => {
                    fixed.copy_from_slice(given);
                    fixed
                }
                None => {
                    more = given.to_vec();
                    &more
                }
            }
        };
        let depth = unsafe { depth.as_ref() }.copied().unwrap_or(0);
        with_state(this, |list, s| s.set_targets(list, &handles, depth));
    }
    pub(super) extern "system" fn draw(
        this: This,
        vertices: u32,
        instances: u32,
        first: u32,
        first_instance: u32,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: draw");
        super::count_draw();
        super::cut_when_long(this, crate::host::arc::commands::WORK);
        with_state(this, |list, s| {
            s.interface_point(list, this);
            s.draw(list, vertices, instances, first, first_instance)
        });
    }
    pub(super) extern "system" fn dispatch(this: This, x: u32, y: u32, z: u32) {
        let _zone = kelvaroq_tracy::zone_fine!("list: dispatch");
        super::count_dispatch();
        super::cut_when_long(this, crate::host::arc::commands::WORK);
        with_state(this, |list, s| s.dispatch(list, x, y, z, false));
    }
    pub(super) fn dispatch_x(this: This, x: u32, y: u32, z: u32, threads: bool) {
        super::count_dispatch();
        super::cut_when_long(this, crate::host::arc::commands::WORK);
        with_state(this, |list, s| s.dispatch(list, x, y, z, threads));
    }
    pub(super) extern "system" fn dispatch_mesh(this: This, x: u32, y: u32, z: u32) {
        let _zone = kelvaroq_tracy::zone_fine!("list: mesh dispatch");
        super::count_draw();
        if y * z != 1 {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!(x, y, z, "mesh dispatches: one with y or z groups; only x is run (said once)"));
        }
        super::cut_when_long(this, crate::host::arc::commands::MESH);
        with_state(this, |list, s| s.dispatch_mesh(list, x));
    }
    pub(super) extern "system" fn dispatch_mesh_x(
        this: This,
        x: u32,
        _flags: u64,
        indirect: u64,
        _payload: u64,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: mesh dispatch");
        super::count_draw();
        if indirect != 0 {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| tracing::warn!("mesh dispatches: an indirect one dropped (said once)"));
            return;
        }
        super::cut_when_long(this, crate::host::arc::commands::MESH);
        with_state(this, |list, s| s.dispatch_mesh(list, x));
    }
    pub(super) extern "system" fn draw_indexed(
        this: This,
        indices: u32,
        instances: u32,
        first: u32,
        base: i32,
        first_instance: u32,
    ) {
        let _zone = kelvaroq_tracy::zone_fine!("list: draw");
        super::count_draw();
        super::cut_when_long(this, crate::host::arc::commands::WORK);
        with_state(this, |list, s| {
            s.interface_point(list, this);
            s.draw_indexed(list, indices, instances, first, base, first_instance)
        });
    }
}

fn count_draw() {
    DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    DRAWS_RECORDED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    crate::diag::frame_waits::count_frame_event(crate::diag::frame_waits::FrameEvent::Draw);
}

extern "system" fn execute_indirect(
    this: This,
    signature: This,
    max: u32,
    arguments: This,
    offset: u64,
    count: This,
    count_offset: u64,
) {
    let _zone = kelvaroq_tracy::zone_fine!("list: ExecuteIndirect");
    count_draw();
    let Some((stride, args)) = crate::device::signature::layout(signature) else {
        return;
    };
    let address = crate::textures::resource::buffer_bytes(arguments).map(|(p, _)| p as u64 + offset);
    let counter = crate::textures::resource::buffer_bytes(count).map(|(p, _)| p as u64 + count_offset);
    let mut ran = false;
    if let ([[kind, ..]], Some(address)) = (args, address)
        && (count.is_null() || counter.is_some())
    {
        const DISPATCH: u32 = 2;
        const DISPATCH_SINGLE: u32 = 105;
        let kind = if *kind == DISPATCH_SINGLE { DISPATCH } else { *kind };
        const MESH: u32 = 10;
        let units = if kind == MESH { crate::host::arc::commands::MESH } else { crate::host::arc::commands::WORK };
        cut_when_long(this, units);
        with_state(this, |list, s| {
            ran = s.execute_indirect(list, (kind, stride, max), address, counter);
            if kind != DISPATCH {
                s.queried(list, ran);
            }
        });
    } else {
        #[cfg(feature = "diagnostics")]
        crate::pipeline::note_why(format!(
            "indirect signature {args:?}: arguments in a buffer {}, count in a buffer {}",
            address.is_some(),
            count.is_null() || counter.is_some()
        ));
    }
    if ran {
        return;
    }
    INDIRECT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    static SEEN: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(signature as usize)) {
        seen.push(signature as usize);
        tracing::warn!(
            stride,
            ?args,
            max,
            address = ?address.map(|a| format!("{a:#x}")),
            counted = !count.is_null(),
            "indirect execution: dropped (said once per signature)"
        );
    }
}

pub(crate) fn take_indirect() -> u64 {
    INDIRECT.swap(0, std::sync::atomic::Ordering::Relaxed)
}
static INDIRECT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn count_dispatch() {
    DISPATCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
static DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DRAWS_RECORDED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DISPATCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn draws_recorded() -> u64 {
    DRAWS_RECORDED.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn take_counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (DRAWS.swap(0, Relaxed), DISPATCHES.swap(0, Relaxed))
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ValueWait {
    address: u64,
    comparison: u32,
    reference: u64,
    wide: bool,
}

impl ValueWait {
    #[cfg(test)]
    pub(crate) fn for_test(address: u64, comparison: u32, reference: u64, wide: bool) -> Self {
        Self { address, comparison, reference, wide }
    }

    pub(crate) fn met(&self) -> bool {
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        let met = self.holds();
        #[cfg(feature = "diagnostics")]
        {
            use crate::diag::copy_counts::{C, add};
            add(C::WaitChecks, 1);
            add(C::WaitCheckNs, started.elapsed().as_nanos() as u64);
        }
        met
    }

    fn holds(&self) -> bool {
        let bytes = if self.wide { 8 } else { 4 };
        if self.address == 0 {
            return !crate::host::compute_queue::asynchronous();
        }
        let mut raw = [0u8; 8];
        if !crate::host::read_into(self.address as *const u8, &mut raw[..bytes]) {
            return !crate::host::compute_queue::asynchronous();
        }
        self.holds_for(u64::from_le_bytes(raw))
    }

    pub(crate) fn now(&self) -> Option<u64> {
        let bytes = if self.wide { 8 } else { 4 };
        let mut raw = [0u8; 8];
        (self.address != 0 && crate::host::read_into(self.address as *const u8, &mut raw[..bytes]))
            .then(|| u64::from_le_bytes(raw))
    }

    pub(crate) fn place(&self) -> (usize, usize) {
        (self.address as usize, if self.wide { 8 } else { 4 })
    }

    pub(crate) fn holds_for(&self, value: u64) -> bool {
        let (value, reference) = if self.wide {
            (value, self.reference)
        } else {
            (value & 0xFFFF_FFFF, self.reference & 0xFFFF_FFFF)
        };
        match self.comparison {
            1 => false,
            2 => value < reference,
            3 => value == reference,
            4 => value <= reference,
            5 => value > reference,
            6 => value != reference,
            7 => value >= reference,
            8 => true,
            _ => !crate::host::compute_queue::asynchronous(),
        }
    }
}

fn wait_for(this: This, address: u64, comparison: u32, reference: u64, wide: bool) {
    let _zone = kelvaroq_tracy::zone_fine!("list: wait for a memory value");
    let wait = ValueWait {
        address,
        comparison,
        reference,
        wide,
    };
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
        tracing::debug!(
            address = format_args!("{address:#x}"),
            comparison,
            reference,
            wide,
            met = wait.met(),
            "command lists: a list waits for a memory value"
        );
    }
    #[cfg(feature = "diagnostics")]
    if let Some(host) = host_list(this) {
        crate::diag::capture::op(std::ptr::from_ref(host) as usize, || {
            format!(
                "WAIT VALUE at {address:#x} comparison {comparison} reference {reference:#x} wide {wide} met {}",
                wait.met()
            )
        });
    }
    cut(this, wait);
}
extern "system" fn wait_value(this: This, address: u64, comparison: u32, reference: u64) {
    wait_for(this, address, comparison, reference, false);
}
extern "system" fn wait_value64(this: This, address: u64, comparison: u32, reference: u64) {
    wait_for(this, address, comparison, reference, true);
}

extern "system" fn barrier_groups(this: This, count: u32, groups: *const u8) {
    let _zone = kelvaroq_tracy::zone_fine!("list: barrier groups");
    #[cfg(feature = "diagnostics")]
    if count > 0 {
        crate::diag::copy_counts::add(crate::diag::copy_counts::C::WaitsForGroups, 1);
    }
    if count > 0 && crate::presentation::upscale::rr::early_armed() {
        with_state(this, |list, state| crate::presentation::upscale::rr::before_discard(list, state, count, groups));
    }
    if count > 0
        && let Some(list) = host_list(this)
    {
        let _orders = crate::submission::barriers::title_groups(list, count, groups);
        #[cfg(feature = "diagnostics")]
        if _orders {
            crate::submission::barriers::title_ordered_indirect(list);
        }
    }
}

extern "system" fn write32(this: This, address: u64, value: u32, _flush: u32, _flags: u32) {
    crate::submission::queue::host_queues::write(crate::submission::queue::host_queues::WRITE_VALUE32);
    value_written(this, address, u64::from(value));
    write_value(this, address, Written::Value(u64::from(value)), 4);
}
extern "system" fn write64(this: This, address: u64, value: u64, _flush: u32, flags: u32) {
    const GPU_TIMESTAMP: u32 = 1;
    const SYSTEM_TIMESTAMP: u32 = 2;
    let what = match flags {
        GPU_TIMESTAMP => Written::GpuTimestamp,
        SYSTEM_TIMESTAMP => Written::SystemTimestamp,
        _ => Written::Value(value),
    };
    crate::submission::queue::host_queues::write(match what {
        Written::GpuTimestamp => crate::submission::queue::host_queues::WRITE_GPU_CLOCK,
        Written::SystemTimestamp => crate::submission::queue::host_queues::WRITE_SYSTEM_CLOCK,
        _ => crate::submission::queue::host_queues::WRITE_VALUE64,
    });
    if let Written::Value(value) = what {
        value_written(this, address, value);
        write_value(this, address, what, 8);
    } else {
        defer_write(this, address, what, 8);
    }
}

fn write_value(this: This, address: u64, what: Written, bytes: usize) {
    if address != 0 && crate::host::late() && host_list(this).is_some() && waited(address, bytes) {
        crate::submission::queue::host_queues::write(crate::submission::queue::host_queues::WRITE_WAITED);
        end_at_write(this, address, what, bytes);
        return;
    }
    defer_write(this, address, what, bytes);
}

fn value_written(this: This, address: u64, value: u64) {
    let _zone = kelvaroq_tracy::zone_fine!("list: write a value");
    if address == 0 || this.is_null() {
        return;
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = value;
    #[cfg(feature = "diagnostics")]
    if let Some(host) = host_list(this) {
        crate::diag::capture::op(std::ptr::from_ref(host) as usize, || {
            format!("WRITE VALUE at {address:#x} value {value:#x}")
        });
    }
}

fn defer_write(this: This, address: u64, what: Written, bytes: usize) {
    if address == 0 {
        return;
    }
    if let Some(list) = host_list(this) {
        defer_write_on(list, address, what, bytes);
        return;
    }
    let _ = this;
    what.write(address as *mut u8, bytes);
}

fn defer_write_on(list: &crate::host::HostList, address: u64, what: Written, bytes: usize) {
    if crate::memory::streamed::card_pieces::holds(address, bytes as u64) {
        crate::memory::streamed::card_pieces::refused(crate::memory::streamed::card_pieces::Refused::ListWrite, address, bytes as u64);
        return;
    }
    crate::memory::buffer_objects::destination(address as usize, bytes);
    if crate::memory::regions::touches_owned(address as usize, bytes) {
        crate::memory::regions::refused(crate::memory::regions::Refused::Write, address as usize, bytes);
    }
    list.defer_write(address as *mut u8, what, bytes);
}

const METHODS: [(usize, *const ()); 52] = [
    (0, list_query as *const ()),
    (2, list_release as *const ()),
    (7, object::parent_device as *const ()),
    (8, list_type as *const ()),
    (9, close as *const ()),
    (10, reset as *const ()),
    (12, state::draw as *const ()),
    (13, state::draw_indexed as *const ()),
    (14, state::dispatch as *const ()),
    (15, copy_buffer_region as *const ()),
    (16, copy_texture_region as *const ()),
    (17, copy_resource as *const ()),
    (19, resolve as *const ()),
    (20, state::topology as *const ()),
    (21, state::viewports as *const ()),
    (22, state::scissors as *const ()),
    (23, state::blend_factor as *const ()),
    (24, state::stencil_ref as *const ()),
    (25, set_pipeline as *const ()),
    (26, barrier as *const ()),
    (32, state::heaps as *const ()),
    (33, ignored_state as *const ()),
    (34, ignored_state as *const ()),
    (35, state::compute_table as *const ()),
    (36, state::graphics_table as *const ()),
    (37, state::compute_constant as *const ()),
    (38, state::graphics_constant as *const ()),
    (39, state::compute_constants as *const ()),
    (40, state::graphics_constants as *const ()),
    (41, state::compute_view as *const ()),
    (42, state::graphics_view as *const ()),
    (43, state::compute_srv as *const ()),
    (44, state::graphics_srv as *const ()),
    (45, state::compute_uav as *const ()),
    (46, state::graphics_uav as *const ()),
    (47, state::index_buffer as *const ()),
    (48, state::vertex_buffers as *const ()),
    (50, state::targets as *const ()),
    (51, clear_dsv as *const ()),
    (52, clear_rtv as *const ()),
    (59, execute_indirect as *const ()),
    (60, copy_memory as *const ()),
    (68, state::depth_bounds as *const ()),
    (69, write32 as *const ()),
    (70, write64 as *const ()),
    (71, wait_value as *const ()),
    (72, wait_value64 as *const ()),
    (73, ignored_state as *const ()),
    (83, copy_texture_region_x as *const ()),
    (84, copy_resource_x as *const ()),
    (124, ignored_state as *const ()),
    (127, state::dispatch_mesh as *const ()),
];
const MORE_METHODS: [(usize, *const ()); 9] = [
    (28, begin_query as *const ()),
    (29, end_query as *const ()),
    (30, resolve_queries as *const ()),
    (78, dispatch_x as *const ()),
    (98, state::dispatch_mesh_x as *const ()),
    (99, driver_hint as *const ()),
    (129, sync_cache as *const ()),
    (130, sync_wait as *const ()),
    (137, reset_x as *const ()),
];

const fn newer_slot(slot: usize) -> usize {
    if slot >= 59 { slot + 2 } else { slot }
}

const NEWER_METHODS: [(usize, *const ()); 3] = [
    (142, state::quad_mask as *const ()),
    (146, barrier_groups as *const ()),
    (148, allocate_upload as *const ()),
];

const fn list_table(newer: bool) -> [*const (); 160] {
    let mut f = object::d3d12_object(object::missing_table::<LIST, 160>());
    let mut i = 0;
    while i < METHODS.len() + MORE_METHODS.len() {
        let (slot, method) = if i < METHODS.len() {
            METHODS[i]
        } else {
            MORE_METHODS[i - METHODS.len()]
        };
        f[if newer { newer_slot(slot) } else { slot }] = method;
        i += 1;
    }
    let mut i = 0;
    while newer && i < NEWER_METHODS.len() {
        f[NEWER_METHODS[i].0] = NEWER_METHODS[i].1;
        i += 1;
    }
    f
}

static LIST_FUNCTIONS: Table<160> = Table(list_table(false));
static NEWER_LIST_FUNCTIONS: Table<160> = Table(list_table(true));
