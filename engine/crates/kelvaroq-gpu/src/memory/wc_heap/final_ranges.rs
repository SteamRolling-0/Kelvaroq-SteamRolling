// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

use crate::memory::finals::{Class, Ended};

#[derive(Clone, Copy)]
struct Creating {
    bind: u16,
    mem_flags: u16,
    allocates: bool,
    initial_data: bool,
    ring: bool,
    taken_ring: bool,
    object_ring: bool,
    registered: Option<(usize, usize, bool)>,
    readback: bool,
    decided: Option<Result<crate::memory::buffer_objects::Heap, crate::memory::buffer_objects::Out>>,
}

thread_local! {
    static CREATING: Cell<Option<Creating>> = const { Cell::new(None) };
    static OBJECT: std::cell::RefCell<Option<std::sync::Arc<crate::memory::buffer_objects::Object>>> =
        const { std::cell::RefCell::new(None) };
    static RING_DEPTH: Cell<u32> = const { Cell::new(0) };
    static TAKEN_RING_DEPTH: Cell<u32> = const { Cell::new(0) };
    static OBJECT_RING_DEPTH: Cell<u32> = const { Cell::new(0) };
}

pub fn ring_filling(entering: bool) {
    RING_DEPTH.with(|d| d.set(if entering { d.get() + 1 } else { d.get().saturating_sub(1) }));
}

#[cfg(feature = "diagnostics")]
pub(crate) fn creation_under_way() -> Option<(u16, u16, bool)> {
    CREATING.with(Cell::get).map(|c| (c.bind, c.mem_flags, c.ring))
}

pub fn taken_rings_making(entering: bool) {
    TAKEN_RING_DEPTH.with(|d| d.set(if entering { d.get() + 1 } else { d.get().saturating_sub(1) }));
}

pub fn object_rings_making(entering: bool) {
    OBJECT_RING_DEPTH.with(|d| d.set(if entering { d.get() + 1 } else { d.get().saturating_sub(1) }));
}

fn take_bind(bind: u16) -> bool {
    bind & 0x80 != 0 || bind == 0x104 || bind == 0x108
}

fn class_bind(c: &Creating) -> u16 {
    if c.object_ring && c.bind & 0x80 == 0 { c.bind & !0x100 } else { c.bind }
}

pub fn creating(bind: u16, mem_flags: u16, allocates: bool, initial_data: bool) {
    let ring = RING_DEPTH.with(Cell::get) > 0;
    let taken_ring = ring && TAKEN_RING_DEPTH.with(Cell::get) > 0;
    let object_ring = ring && OBJECT_RING_DEPTH.with(Cell::get) > 0;
    CREATING.with(|c| {
        c.set(Some(Creating {
            bind,
            mem_flags,
            allocates,
            initial_data,
            ring,
            taken_ring,
            object_ring,
            registered: None,
            readback: false,
            decided: None,
        }))
    });
    OBJECT.with(|o| o.borrow_mut().take());
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum Left {
    Ring,
    Readback,
    Overlap,
}

#[cfg(feature = "diagnostics")]
const LEFTS: usize = 3;

pub(crate) fn registering(start: usize, len: usize) -> crate::memory::shadow::Registered {
    use crate::memory::shadow::Registered;
    let Some(mut c) = CREATING.with(Cell::get) else { return Registered::Mirrored };
    if c.registered.is_some() {
        return Registered::Mirrored;
    }
    if c.allocates
        && c.bind & 0x80 != 0
        && (c.mem_flags >> 3) & 2 != 0
        && c.mem_flags & 0x1F80 != 0x980
        && len > 0
    {
        let coherent = crate::memory::regions::in_coherent(start, len);
        if (coherent || crate::memory::regions::in_wc_heap(start, len)) && crate::memory::regions::take(start, len) {
            c.registered = Some((start, len, true));
            c.readback = true;
            c.decided = Some(Err(crate::memory::buffer_objects::Out::ReadbackObject));
            CREATING.with(|cell| cell.set(Some(c)));
            crate::memory::copy_back::readbacks::created(start, len, coherent);
            return Registered::Taken(true);
        }
    }
    let candidate = c.allocates
        && take_bind(class_bind(&c))
        && c.mem_flags & 3 <= 1
        && c.mem_flags & 0x1F80 != 0x980
        && crate::memory::regions::in_wc_heap(start, len);
    let left = if !candidate {
        None
    } else if c.ring && !c.taken_ring {
        Some(Left::Ring)
    } else if (c.mem_flags >> 3) & 2 != 0 {
        Some(Left::Readback)
    } else if !crate::memory::regions::take(start, len) {
        Some(Left::Overlap)
    } else {
        None
    };
    let taken = candidate && left.is_none();
    c.registered = Some((start, len, taken));
    let object = if taken {
        c.decided = Some(Err(crate::memory::buffer_objects::Out::GpuWrite));
        None
    } else if c.allocates && len > 0 && c.mem_flags & 0x1F80 != 0x980 {
        let decided = crate::memory::buffer_objects::decide(class_bind(&c), c.mem_flags, start, len);
        c.decided = Some(decided);
        decided.ok().map(|heap| crate::memory::buffer_objects::Object::new(start, len, c.bind, c.mem_flags, heap, true, false))
    } else {
        None
    };
    CREATING.with(|cell| cell.set(Some(c)));
    #[cfg(feature = "diagnostics")]
    if let Some(why) = left {
        counts::add(counts::LEFT + why as usize, 1);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = left;
    if let Some(object) = object {
        OBJECT.with(|o| *o.borrow_mut() = Some(object.clone()));
        return Registered::Uploaded(object);
    }
    if taken { Registered::Taken(c.initial_data) } else { Registered::Mirrored }
}

fn object_created(resource: &Resource) -> bool {
    let Some(mut c) = CREATING.with(Cell::get) else { return false };
    let object = match OBJECT.with(|o| o.borrow_mut().take()) {
        Some(object) => {
            if object.start != resource.memory {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::warn!(
                        registered = format_args!("{:#x}", object.start),
                        memory = format_args!("{:#x}", resource.memory),
                        "buffer objects: the resource registered inside a creation is not at the buffer's memory (said once)"
                    );
                });
            }
            Some(object)
        }
        None if c.registered.is_none() && resource.memory != 0 && resource.len > 0 && !resource.texture() => {
            let decided = crate::memory::buffer_objects::decide(class_bind(&c), c.mem_flags, resource.memory, resource.len);
            c.decided = Some(decided);
            CREATING.with(|cell| cell.set(Some(c)));
            decided.ok().map(|heap| {
                let object =
                    crate::memory::buffer_objects::Object::new(resource.memory, resource.len, c.bind, c.mem_flags, heap, false, false);
                crate::memory::shadow::register_object(object.clone());
                object
            })
        }
        None => None,
    };
    #[cfg(feature = "diagnostics")]
    if crate::memory::regions::in_wc_heap(resource.memory, 0) || crate::memory::regions::in_coherent(resource.memory, 0) {
        use crate::memory::buffer_objects::seen::Verdict;
        let verdict = match c.decided {
            Some(Ok(heap)) => Verdict::Registered(heap),
            Some(Err(why)) => Verdict::Out(why),
            None if resource.texture() => Verdict::Texture,
            None => Verdict::Undecided,
        };
        crate::memory::buffer_objects::seen::seen(resource.memory, resource.len, false, verdict, object.as_deref());
    }
    let stale = match &object {
        Some(object) => crate::memory::buffer_objects::created(object),
        None => crate::memory::buffer_objects::allocated_over(resource.memory, resource.len),
    };
    for gone in stale {
        crate::memory::shadow::let_go_object(&gone);
    }
    object.is_some_and(|o| o.start == resource.memory)
}

pub fn create_ended(ok: bool) {
    OBJECT.with(|o| o.borrow_mut().take());
    let Some(c) = CREATING.with(Cell::take) else { return };
    if ok && let Some(Err(why)) = c.decided {
        crate::memory::buffer_objects::left_out(why);
    }
    if let Some((start, len, true)) = c.registered {
        if c.readback {
            if !ok {
                crate::memory::copy_back::readbacks::released(start);
                crate::memory::regions::untake(start);
                crate::memory::shadow::let_go_taken(start as u64);
            }
            let _ = len;
        } else if ok {
            #[cfg(feature = "diagnostics")]
            {
                let class = usize::from(c.bind & 0x80 == 0) * 2 + usize::from(c.initial_data);
                counts::add(counts::TAKEN + class, 1);
                counts::add(counts::TAKEN_BYTES + class, len as u64);
                if c.ring {
                    TAKEN_RINGS.fetch_add(1, Relaxed);
                    TAKEN_RING_BYTES.fetch_add(len as u64, Relaxed);
                }
            }
            #[cfg(not(feature = "diagnostics"))]
            let _ = len;
        } else {
            crate::memory::regions::untake(start);
            crate::memory::shadow::let_go_taken(start as u64);
            #[cfg(feature = "diagnostics")]
            counts::add(counts::FAILED, 1);
        }
    } else if ok && c.registered.is_none() && c.allocates && take_bind(class_bind(&c)) && c.mem_flags & 3 <= 1 {
        #[cfg(feature = "diagnostics")]
        counts::add(counts::UNREGISTERED, 1);
    }
}

pub fn created_borrowed(resource: Resource) {
    use crate::memory::buffer_objects::Out;
    if !BORROWED_RELEASES.load(Relaxed)
        || resource.memory == 0
        || resource.len == 0
        || resource.texture()
    {
        return;
    }
    let (start, len) = (resource.memory, resource.len);
    if !crate::memory::regions::in_wc_heap(start, 0) && !crate::memory::regions::in_coherent(start, 0) {
        return;
    }
    let Some(c) = CREATING.with(Cell::get) else { return };
    let decided = if c.registered.is_some() {
        Err(Out::Api)
    } else {
        crate::memory::buffer_objects::decide(class_bind(&c), c.mem_flags, start, len).and_then(|heap| {
            if crate::memory::shadow::meets_registered(start, len) || crate::memory::buffer_objects::meets(start, len) {
                Err(Out::Over)
            } else {
                Ok(heap)
            }
        })
    };
    let object = decided.ok().map(|heap| crate::memory::buffer_objects::Object::new(start, len, c.bind, c.mem_flags, heap, false, true));
    let decided = match &object {
        Some(object) if crate::memory::buffer_objects::created_borrowed(object) => {
            crate::memory::shadow::register_object(object.clone());
            decided
        }
        Some(_) => Err(Out::Over),
        None => decided,
    };
    if let Err(why) = decided {
        crate::memory::buffer_objects::borrowed_out(why);
    }
    #[cfg(feature = "diagnostics")]
    {
        use crate::memory::buffer_objects::seen::Verdict;
        let verdict = match decided {
            Ok(heap) => Verdict::Registered(heap),
            Err(why) => Verdict::Out(why),
        };
        crate::memory::buffer_objects::seen::seen(start, len, true, verdict, object.as_deref().filter(|_| decided.is_ok()));
    }
}

static BORROWED_RELEASES: AtomicBool = AtomicBool::new(false);

pub fn borrowed_releases_seen() {
    BORROWED_RELEASES.store(true, Relaxed);
}

pub fn buffer_releasing(resource: Resource) {
    if resource.memory == 0 || resource.mem_flags & 4 != 0 {
        return;
    }
    if let Some(object) = crate::memory::buffer_objects::released_borrowed(resource.memory) {
        crate::memory::shadow::let_go_object(&object);
    }
    #[cfg(feature = "diagnostics")]
    crate::memory::buffer_objects::seen::gone(resource.memory, true);
}

#[derive(Clone, Copy, Debug)]
pub struct RingWatch {
    pub tls_index: Option<u32>,
    pub flags_at: usize,
    pub flags_mask: u8,
    pub live_counter: usize,
    pub snapshot_counter: usize,
}

pub fn watch_rings(watch: RingWatch) {
    #[cfg(feature = "diagnostics")]
    crate::memory::buffer_objects::rings::watch(watch);
    #[cfg(not(feature = "diagnostics"))]
    let _ = watch;
}

pub fn watched_ring_locked(name: usize, ring: usize, member: Option<u8>, members: [usize; 3], count: u8, counter: u64) {
    #[cfg(feature = "diagnostics")]
    crate::memory::buffer_objects::rings::opened(name, ring, member, members, count, counter);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (name, ring, member, members, count, counter);
}

fn is_taken(resource: &Resource) -> bool {
    resource.len > 0
        && crate::memory::regions::touches_taken(resource.memory, resource.len)
        && crate::memory::regions::in_taken(resource.memory, resource.len)
}

static READ_LOCKS_TAKEN: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
static TAKEN_RINGS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
static TAKEN_RING_BYTES: AtomicU64 = AtomicU64::new(0);

static STALE_TAKES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn stale_entry(copy: bool) {
    #[cfg(feature = "diagnostics")]
    {
        counts::add(counts::STALE_ENTRIES, 1);
        counts::add(counts::STALE_COPIES, u64::from(copy));
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = copy;
}

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) struct Buf {
    pub(crate) len: usize,
    pub(crate) bind: u16,
    pub(crate) initial_data: bool,
    pub(crate) write_locks: u64,
    pub(crate) taken: bool,
    pub(crate) lock_uploads: u64,
    pub(crate) ring: bool,
    #[cfg(feature = "diagnostics")]
    pub(crate) chain: [u64; crate::diag::title_writers::DEPTH],
    #[cfg(feature = "diagnostics")]
    pub(crate) check: Option<(u64, Option<u64>)>,
}

static REGISTRY: Mutex<BTreeMap<usize, Buf>> = Mutex::new(BTreeMap::new());
static ANY_BUFFER: AtomicBool = AtomicBool::new(false);

fn registry_on() -> bool {
    cfg!(feature = "diagnostics")
}

pub(crate) fn registry() -> std::sync::MutexGuard<'static, BTreeMap<usize, Buf>> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(feature = "diagnostics")]
pub(crate) fn any_buffer() -> bool {
    ANY_BUFFER.load(Relaxed)
}

pub(crate) fn meeting(map: &BTreeMap<usize, Buf>, from: usize, to: usize) -> impl Iterator<Item = (usize, &Buf)> {
    let before = map.range(..from).next_back().filter(|(m, b)| *m + b.len > from);
    before.into_iter().chain(map.range(from..to)).map(|(&m, b)| (m, b))
}

#[derive(Clone, Copy, Debug)]
pub struct Resource {
    pub mem_flags: u16,
    pub bind: u16,
    pub memory: usize,
    pub len: usize,
}

impl Resource {
    fn texture(&self) -> bool {
        self.mem_flags & 0x1F80 == 0x980
    }

    fn owned_here(&self) -> bool {
        self.mem_flags & 4 != 0 && self.mem_flags & 3 <= 1
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Lock {
    pub ptr: usize,
    pub size: usize,
    pub mode: u8,
    pub resource: Option<Resource>,
}

struct Open {
    end: usize,
    openers: u32,
}

static OPEN: Mutex<BTreeMap<usize, Open>> = Mutex::new(BTreeMap::new());

fn open() -> std::sync::MutexGuard<'static, BTreeMap<usize, Open>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_pairs() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_WC_LOCK_PAIRS").is_ok_and(|v| v.trim() == "0");
        let said = if on { "on" } else { "off" };
        tracing::info!("write-combined heap: unlocks paired with their locks (KELVAROQ_WC_LOCK_PAIRS): {said}");
        on
    })
}

pub fn locked(lock: Lock) {
    if lock.ptr == 0 || lock.size == 0 {
        return;
    }
    if let Some(rb) = lock.resource.and_then(|r| crate::memory::copy_back::readbacks::at(r.memory)) {
        crate::memory::copy_back::readbacks::locked(&rb, lock.mode == 1);
        return;
    }
    if let Some(object) = lock_object(&lock) {
        if lock.mode == 1 {
            object.leave(crate::memory::buffer_objects::Leave::ReadLock);
        } else {
            crate::memory::buffer_objects::lock_opened(&object);
        }
        return;
    }
    if lock.mode == 1 {
        if let Some(resource) = lock.resource
            && is_taken(&resource)
        {
            if READ_LOCKS_TAKEN.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(
                    memory = format_args!("{:#x}", resource.memory),
                    len = resource.len,
                    bind = format_args!("{:#x}", resource.bind),
                    "a read lock on a buffer the GPU owns: the title reads GPU output that \
                     title memory does not hold (said once; counted)"
                );
            }
        }
        return;
    }
    let Some(end) = lock.ptr.checked_add(lock.size) else { return };
    if !crate::memory::regions::meets_wc_heap(lock.ptr, lock.size) {
        return;
    }
    crate::memory::finals::end(lock.ptr, end, Ended::LockOpened);
    #[cfg(feature = "diagnostics")]
    {
        counts::add(counts::LOCKS, 1);
        forget_ended(lock.ptr, end);
    }
    if registry_on()
        && let Some(resource) = lock.resource
        && let Some(b) = registry().get_mut(&resource.memory)
    {
        b.write_locks += 1;
        #[cfg(feature = "diagnostics")]
        if b.taken {
            counts::add(counts::TAKEN_LOCKS, 1);
        }
    }
    let mut open = open();
    let entry = open.entry(lock.ptr).or_insert(Open { end, openers: 0 });
    entry.end = entry.end.max(end);
    entry.openers += 1;
}

fn lock_object(lock: &Lock) -> Option<std::sync::Arc<crate::memory::buffer_objects::Object>> {
    let object = lock
        .resource
        .and_then(|resource| crate::memory::buffer_objects::at(resource.memory))
        .or_else(|| crate::memory::buffer_objects::holding(lock.ptr))?;
    object.in_class().then_some(object)
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum NotFinal {
    NoLock,
    StillOpen,
    NotWrite,
    Texture,
    NotOwned,
}

#[cfg(feature = "diagnostics")]
const NOT_FINALS: usize = 5;

pub fn unlocking(lock: Lock) {
    if lock.ptr == 0 || lock.size == 0 {
        return;
    }
    if let Some(rb) = lock.resource.and_then(|r| crate::memory::copy_back::readbacks::at(r.memory)) {
        crate::memory::copy_back::readbacks::closing(&rb);
        return;
    }
    if lock.mode == 1 && lock_pairs() {
        #[cfg(feature = "diagnostics")]
        counts::add(counts::NOT_FINAL + NotFinal::NotWrite as usize, 1);
        return;
    }
    if lock.mode != 1
        && let Some(object) = lock_object(&lock)
    {
        crate::memory::buffer_objects::lock_closing(&object);
        let how = crate::memory::shadow::object_written(&object);
        crate::memory::buffer_objects::closed(&object, how);
        return;
    }
    let Some(resource) = lock.resource else { return };
    if !crate::memory::regions::meets_wc_heap(lock.ptr, lock.size) {
        return;
    }
    let seen = {
        let mut open = open();
        match open.get_mut(&lock.ptr) {
            None => None,
            Some(entry) => {
                entry.openers -= 1;
                let last = entry.openers == 0;
                if last {
                    open.remove(&lock.ptr);
                }
                Some(last)
            }
        }
    };
    if seen.is_some() && lock.mode != 1 && is_taken(&resource) {
        let now = crate::memory::shadow::taken_written(resource.memory as u64);
        if registry_on()
            && let Some(b) = registry().get_mut(&resource.memory)
        {
            b.lock_uploads += 1;
        }
        #[cfg(feature = "diagnostics")]
        check::now(resource.memory);
        #[cfg(feature = "diagnostics")]
        counts::add(if now.is_some() { counts::TAKEN_UNLOCKS } else { counts::TAKEN_UNLOCKS_LOST }, 1);
        #[cfg(not(feature = "diagnostics"))]
        let _ = now;
        return;
    }
    let (start, end) = (
        lock.ptr.max(resource.memory),
        lock.ptr.saturating_add(lock.size).min(resource.memory.saturating_add(resource.len)),
    );
    let why = match seen {
        None => Some(NotFinal::NoLock),
        Some(false) => Some(NotFinal::StillOpen),
        _ if lock.mode != 2 => Some(NotFinal::NotWrite),
        _ if resource.texture() => Some(NotFinal::Texture),
        _ if !resource.owned_here() || start >= end || !crate::memory::regions::in_wc_heap(start, end - start) => {
            Some(NotFinal::NotOwned)
        }
        _ => None,
    };
    match why {
        Some(why) => {
            #[cfg(feature = "diagnostics")]
            counts::add(counts::NOT_FINAL + why as usize, 1);
            #[cfg(not(feature = "diagnostics"))]
            let _ = why;
        }
        None => {
            crate::memory::finals::make(Class::WcHeap, start, end, resource.memory);
            #[cfg(feature = "diagnostics")]
            {
                counts::add(counts::UNLOCK_FINAL, 1);
                counts::add(counts::UNLOCK_FINAL_BYTES, (end - start) as u64);
                forget_ended(start, end);
            }
        }
    }
}

pub fn created(resource: Resource, initial_data: bool) {
    let uploaded = object_created(&resource);
    let mine = stale_takes(&resource);
    if resource.memory == 0 || resource.len == 0 || !resource.owned_here() {
        return;
    }
    let Some(end) = resource.memory.checked_add(resource.len) else { return };
    if !crate::memory::regions::in_wc_heap(resource.memory, resource.len) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    forget_ended(resource.memory, end);
    let taken = mine.is_some() && crate::memory::regions::in_taken(resource.memory, resource.len);
    let ring = CREATING.with(Cell::get).is_some_and(|c| c.ring);
    if registry_on() {
        let mut map = registry();
        let gone: Vec<usize> = meeting(&map, resource.memory, end).map(|(m, _)| m).collect();
        for m in gone {
            map.remove(&m);
        }
        map.insert(
            resource.memory,
            Buf {
                len: resource.len,
                bind: resource.bind,
                initial_data,
                write_locks: 0,
                taken,
                lock_uploads: 0,
                ring,
                #[cfg(feature = "diagnostics")]
                chain: crate::diag::title_writers::title_chain(),
                #[cfg(feature = "diagnostics")]
                check: None,
            },
        );
        ANY_BUFFER.store(true, Relaxed);
    }
    #[cfg(feature = "diagnostics")]
    if taken && ring {
        check::now(resource.memory);
    }
    if taken || uploaded {
        crate::memory::finals::end(resource.memory, end, Ended::Allocated);
        return;
    }
    if initial_data {
        crate::memory::finals::make(Class::WcHeap, resource.memory, end, resource.memory);
        #[cfg(feature = "diagnostics")]
        {
            counts::add(counts::CREATE_FINAL, 1);
            counts::add(counts::CREATE_FINAL_BYTES, resource.len as u64);
        }
    } else {
        crate::memory::finals::end(resource.memory, end, Ended::Allocated);
        #[cfg(feature = "diagnostics")]
        counts::add(counts::CREATE_PLAIN, 1);
    }
}

pub fn released(memory: usize, cpu_kind: u8) {
    if memory == 0 {
        return;
    }
    if let Some(object) = crate::memory::buffer_objects::released(memory) {
        crate::memory::shadow::let_go_object(&object);
    }
    #[cfg(feature = "diagnostics")]
    crate::memory::buffer_objects::seen::gone(memory, false);
    if crate::memory::copy_back::readbacks::released(memory) {
        crate::memory::regions::untake(memory);
        crate::memory::shadow::let_go_taken(memory as u64);
        if registry_on() {
            registry().remove(&memory);
        }
        return;
    }
    if cpu_kind > 1 {
        return;
    }
    if crate::memory::regions::untake(memory) {
        crate::memory::shadow::let_go_taken(memory as u64);
        #[cfg(feature = "diagnostics")]
        counts::add(counts::TAKEN_RELEASED, 1);
    }
    if registry_on() {
        registry().remove(&memory);
    }
    #[cfg(feature = "diagnostics")]
    {
        counts::add(counts::RELEASES, 1);
        let mut ended = ended_notes();
        let gone: Vec<usize> =
            ended.range(memory..).take_while(|(_, v)| v.1 == memory).map(|(&s, _)| s).collect();
        for s in gone {
            ended.remove(&s);
        }
    }
    crate::memory::finals::end_origin(Class::WcHeap, memory, Ended::BufferReleased);
}

fn stale_takes(resource: &Resource) -> Option<usize> {
    let mine = CREATING.with(Cell::get).and_then(|c| c.registered).filter(|r| r.2).map(|r| r.0);
    if resource.memory == 0 || resource.len == 0 || resource.mem_flags & 4 == 0 {
        return mine;
    }
    for start in crate::memory::regions::taken_meeting(resource.memory, resource.len) {
        if Some(start) == mine {
            continue;
        }
        crate::memory::copy_back::readbacks::released(start);
        crate::memory::regions::untake(start);
        crate::memory::shadow::let_go_taken(start as u64);
        if STALE_TAKES.fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                taken = format_args!("{start:#x}"),
                memory = format_args!("{:#x}", resource.memory),
                len = resource.len,
                bind = format_args!("{:#x}", resource.bind),
                "a buffer was created over a buffer the GPU owns whose release was not seen: the old one is given \
                 back (said once; counted)"
            );
        }
    }
    mine
}

#[cfg(feature = "diagnostics")]
static ENDED: Mutex<BTreeMap<usize, (usize, usize)>> = Mutex::new(BTreeMap::new());

#[cfg(feature = "diagnostics")]
fn ended_notes() -> std::sync::MutexGuard<'static, BTreeMap<usize, (usize, usize)>> {
    ENDED.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(feature = "diagnostics")]
pub(crate) fn ended_by_us(f: &crate::memory::finals::Final) {
    ended_notes().insert(f.start, (f.end, f.origin));
}

#[cfg(feature = "diagnostics")]
fn forget_ended(from: usize, to: usize) {
    let mut ended = ended_notes();
    let gone: Vec<usize> = ended.range(..to).rev().take_while(|(_, v)| v.0 > from).map(|(&s, _)| s).collect();
    for s in gone {
        ended.remove(&s);
    }
}

#[cfg(feature = "diagnostics")]
fn inside<V>(map: &BTreeMap<usize, V>, from: usize, to: usize, end_of: impl Fn(&V) -> usize) -> usize {
    map.range(..to)
        .rev()
        .take_while(|(_, v)| end_of(*v) > from)
        .map(|(&s, v)| end_of(v).min(to) - s.max(from))
        .sum()
}

#[cfg(feature = "diagnostics")]
pub(crate) fn states(pieces: &[(usize, usize)]) -> Vec<[usize; 3]> {
    let (Some(&(from, _)), Some(&(_, to))) = (pieces.first(), pieces.last()) else {
        return Vec::new();
    };
    let finals: Vec<(usize, usize)> = crate::memory::finals::meeting(from, to)
        .iter()
        .filter(|f| f.class == Class::WcHeap)
        .map(|f| (f.start, f.end))
        .collect();
    let finals: BTreeMap<usize, usize> = finals.into_iter().collect();
    let open = open();
    let ended = ended_notes();
    pieces
        .iter()
        .map(|&(a, b)| [inside(&finals, a, b, |&e| e), inside(&open, a, b, |v| v.end), inside(&ended, a, b, |v| v.0)])
        .collect()
}

#[cfg(feature = "diagnostics")]
pub(crate) fn refresh(held: &crate::memory::finals::Held, gaps: &[(usize, usize)]) {
    use counts::*;
    let mut bytes = [0usize; 5];
    let mut by_holder = [[0usize; 3]; HOLDERS];
    let mut met = false;
    for &(from, to) in gaps {
        for (a, b) in crate::memory::regions::wc_heap_parts(from, to) {
            met = true;
            let mut at = a;
            let mut plain: Vec<(usize, usize)> = Vec::new();
            for f in crate::memory::finals::meeting(a, b) {
                let (x, y) = (f.start.max(a), f.end.min(b));
                if at < x {
                    plain.push((at, x));
                }
                if f.class == Class::WcHeap {
                    let held = held.holds(&f, x, y);
                    bytes[0] += held;
                    bytes[1] += (y - x) - held;
                } else {
                    plain.push((x, y));
                }
                at = y;
            }
            if at < b {
                plain.push((at, b));
            }
            let parts: Vec<(usize, usize, Holder)> = plain.iter().flat_map(|&(x, y)| holders(x, y)).collect();
            let open = open();
            let ended = ended_notes();
            for (x, y, holder) in parts {
                let o = inside(&open, x, y, |v| v.end);
                let e = inside(&ended, x, y, |v| v.0);
                let n = (y - x).saturating_sub(o + e);
                bytes[2] += o;
                bytes[3] += e;
                bytes[4] += n;
                for (i, v) in [o, e, n].into_iter().enumerate() {
                    by_holder[holder as usize][i] += v;
                }
            }
        }
    }
    if !met {
        return;
    }
    add(REFRESHES, 1);
    for (i, &n) in bytes.iter().enumerate() {
        add(REFRESH_BYTES + i, n as u64);
    }
    let total: usize = bytes.iter().sum();
    if total > 0 && bytes[0] == total {
        add(REFRESHES_HELD, 1);
    }
    if bytes[2] > 0 {
        add(REFRESHES_OPEN, 1);
    }
    if total > 0 && bytes[4] == total {
        add(REFRESHES_NEVER, 1);
    }
    for (h, asked) in by_holder.iter().enumerate() {
        for (i, &n) in asked.iter().enumerate() {
            add(HOLDER_BYTES + 3 * h + i, n as u64);
        }
        if asked.iter().any(|&n| n > 0) {
            add(HOLDER_REFRESHES + h, 1);
        }
    }
}

#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
#[repr(u8)]
enum Holder {
    GpuWriteRing = 0,
    Ring = 1,
    Buffer = 2,
    Nothing = 3,
}

#[cfg(feature = "diagnostics")]
const HOLDERS: usize = 4;

#[cfg(feature = "diagnostics")]
fn holders(from: usize, to: usize) -> Vec<(usize, usize, Holder)> {
    let map = registry();
    let mut out = Vec::new();
    let mut at = from;
    for (m, b) in meeting(&map, from, to) {
        let (x, y) = (m.max(from), (m + b.len).min(to));
        if at < x {
            out.push((at, x, Holder::Nothing));
        }
        let holder = match (b.ring, take_bind(b.bind)) {
            (true, true) => Holder::GpuWriteRing,
            (true, false) => Holder::Ring,
            _ => Holder::Buffer,
        };
        out.push((x, y, holder));
        at = y;
    }
    if at < to {
        out.push((at, to, Holder::Nothing));
    }
    out
}

#[cfg(feature = "diagnostics")]
mod counts {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::{HOLDERS, LEFTS, NOT_FINALS};

    pub(super) const LOCKS: usize = 0;
    pub(super) const UNLOCK_FINAL: usize = 1;
    pub(super) const UNLOCK_FINAL_BYTES: usize = 2;
    pub(super) const NOT_FINAL: usize = 3;
    pub(super) const CREATE_FINAL: usize = NOT_FINAL + NOT_FINALS;
    pub(super) const CREATE_FINAL_BYTES: usize = CREATE_FINAL + 1;
    pub(super) const CREATE_PLAIN: usize = CREATE_FINAL_BYTES + 1;
    pub(super) const RELEASES: usize = CREATE_PLAIN + 1;
    pub(super) const REFRESHES: usize = RELEASES + 1;
    pub(super) const REFRESH_BYTES: usize = REFRESHES + 1;
    pub(super) const REFRESHES_HELD: usize = REFRESH_BYTES + 5;
    pub(super) const REFRESHES_OPEN: usize = REFRESHES_HELD + 1;
    pub(super) const REFRESHES_NEVER: usize = REFRESHES_OPEN + 1;
    pub(super) const TAKEN: usize = REFRESHES_NEVER + 1;
    pub(super) const TAKEN_BYTES: usize = TAKEN + 4;
    pub(super) const LEFT: usize = TAKEN_BYTES + 4;
    pub(super) const FAILED: usize = LEFT + LEFTS;
    pub(super) const UNREGISTERED: usize = FAILED + 1;
    pub(super) const STALE_ENTRIES: usize = UNREGISTERED + 1;
    pub(super) const STALE_COPIES: usize = STALE_ENTRIES + 1;
    pub(super) const TAKEN_LOCKS: usize = STALE_COPIES + 1;
    pub(super) const TAKEN_UNLOCKS: usize = TAKEN_LOCKS + 1;
    pub(super) const TAKEN_UNLOCKS_LOST: usize = TAKEN_UNLOCKS + 1;
    pub(super) const TAKEN_RELEASED: usize = TAKEN_UNLOCKS_LOST + 1;
    pub(super) const HOLDER_BYTES: usize = TAKEN_RELEASED + 1;
    pub(super) const HOLDER_REFRESHES: usize = HOLDER_BYTES + 3 * HOLDERS;
    pub(super) const N: usize = HOLDER_REFRESHES + HOLDERS;

    pub(super) static FRAME: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

    pub(super) fn add(what: usize, n: u64) {
        FRAME[what].fetch_add(n, Relaxed);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    use crate::memory::finals::Reader;
    use crate::memory::finals::counts::*;
    use std::sync::atomic::Ordering::Relaxed;
    let c = take(Class::WcHeap);
    let w: [u64; counts::N] = std::array::from_fn(|i| counts::FRAME[i].swap(0, Relaxed));
    let per = |i: usize| c[i] as f64 / frames;
    let mb = |i: usize| c[i] as f64 / 1e6 / frames;
    let wper = |i: usize| w[i] as f64 / frames;
    let wmb = |i: usize| w[i] as f64 / 1e6 / frames;
    let (now, now_bytes) = now(Class::WcHeap);
    let open = open().len();
    tracing::debug!(
        "  write-combined heap: now {} final ranges, {:.1} MB, {} write locks open; per frame \
         made final: by an unlock {:.1} ({:.2} MB), by a creation with initial data {:.1} ({:.2} MB); {:.1} write \
         locks opened; unlocks made nothing final: no lock seen {:.1}, another lock still open {:.1}, not a write \
         lock {:.1}, a texture {:.1}, not a buffer owned in the heap {:.1}; {:.1} creations without initial data, \
         {:.1} releases",
        now,
        now_bytes as f64 / 1e6,
        open,
        wper(counts::UNLOCK_FINAL),
        wmb(counts::UNLOCK_FINAL_BYTES),
        wper(counts::CREATE_FINAL),
        wmb(counts::CREATE_FINAL_BYTES),
        wper(counts::LOCKS),
        wper(counts::NOT_FINAL + NotFinal::NoLock as usize),
        wper(counts::NOT_FINAL + NotFinal::StillOpen as usize),
        wper(counts::NOT_FINAL + NotFinal::NotWrite as usize),
        wper(counts::NOT_FINAL + NotFinal::Texture as usize),
        wper(counts::NOT_FINAL + NotFinal::NotOwned as usize),
        wper(counts::CREATE_PLAIN),
        wper(counts::RELEASES),
    );
    tracing::debug!(
        "  write-combined heap per frame, final ranges ended by: an event over them {:.1}, a write lock opened {:.1}, \
         the buffer's release {:.1}, a fresh allocation over them {:.2} (expected 0), a copy-back of shader writes \
         {:.2}, another write of ours {:.2}; {:.2} remaps of the runtime's over final ranges (nothing ended); since \
         the start {} ranges ended by copy-backs (final ranges the GPU wrote)",
        per(ENDED + Ended::Replaced as usize),
        per(ENDED + Ended::LockOpened as usize),
        per(ENDED + Ended::BufferReleased as usize),
        per(ENDED + Ended::Allocated as usize),
        per(ENDED + Ended::CopiedBack as usize),
        per(ENDED + Ended::Written as usize),
        per(REMAPS),
        ever(Class::WcHeap, EVER_COPIED_BACK),
    );
    tracing::debug!(
        "  write-combined heap per frame, refreshes of host copies over it: {:.0}, their bytes (where no shader \
         writes) by class: final and held, passed over {:.2} MB; final, copied once {:.2} MB; inside an open lock \
         {:.2} MB; ended by a write of ours since their event {:.2} MB; never had an event {:.2} MB; refreshes all \
         final and held {:.0}, with bytes inside an open lock {:.0}, all never had an event {:.0}; not asked and not \
         copied because final: buffer refreshes {:.0} pieces {:.2} MB ({:.0} refreshes with nothing else to do), root \
         views by size {:.0} pieces {:.2} MB; copied once: buffer refreshes {:.0} ({:.2} MB), root views by size {:.0} \
         ({:.2} MB); read from title memory inside final ranges: buffer refreshes and root views by size {:.2} MB, once per generation {:.2} MB, by \
         the check {:.2} MB",
        wper(counts::REFRESHES),
        wmb(counts::REFRESH_BYTES),
        wmb(counts::REFRESH_BYTES + 1),
        wmb(counts::REFRESH_BYTES + 2),
        wmb(counts::REFRESH_BYTES + 3),
        wmb(counts::REFRESH_BYTES + 4),
        wper(counts::REFRESHES_HELD),
        wper(counts::REFRESHES_OPEN),
        wper(counts::REFRESHES_NEVER),
        per(SKIPS),
        mb(SKIP_BYTES),
        per(SKIPPED_WHOLE),
        per(SKIPS + 1),
        mb(SKIP_BYTES + 1),
        per(UPLOADS),
        mb(UPLOAD_BYTES),
        per(UPLOADS + 1),
        mb(UPLOAD_BYTES + 1),
        mb(READ_INSIDE + Reader::Refresh as usize) + mb(READ_INSIDE + Reader::BySize as usize),
        mb(READ_INSIDE + Reader::Once as usize),
        mb(READ_INSIDE + Reader::Check as usize),
    );
    let holder = |h: Holder| {
        let at = counts::HOLDER_BYTES + 3 * h as usize;
        format!(
            "{:.0} refreshes, {:.2} / {:.2} / {:.2} MB",
            wper(counts::HOLDER_REFRESHES + h as usize),
            wmb(at),
            wmb(at + 1),
            wmb(at + 2)
        )
    };
    tracing::debug!(
        "  write-combined heap per frame, the bytes those refreshes asked about (inside an open lock / ended by a write \
         of ours since their event / never had an event) by what they lie in: ring members with a GPU-write bind left \
         to title memory {}; other ring members {}; buffers that are no ring member {}; no buffer the creation hook saw \
         {}",
        holder(Holder::GpuWriteRing),
        holder(Holder::Ring),
        holder(Holder::Buffer),
        holder(Holder::Nothing),
    );
    report_taken(frames, &w);
    crate::memory::buffer_objects::report(frames);
}

#[cfg(feature = "diagnostics")]
fn report_taken(frames: f64, w: &[u64; counts::N]) {
    use counts::*;
    let wper = |i: usize| w[i] as f64 / frames;
    let wmb = |i: usize| w[i] as f64 / 1e6 / frames;
    let taken: u64 = (0..4).map(|i| w[TAKEN + i]).sum();
    let taken_bytes: u64 = (0..4).map(|i| w[TAKEN_BYTES + i]).sum();
    static LAST: Mutex<[u64; 5]> = Mutex::new([0; 5]);
    let ups: [u64; 5] = std::array::from_fn(|i| crate::memory::shadow::OWNED_UPLOADS[i].load(Relaxed));
    let up = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let d: [u64; 5] = std::array::from_fn(|i| ups[i] - last[i]);
        *last = ups;
        d
    };
    let [copies, copy_bytes] = crate::memory::shadow::taken_copies();
    let [ranges, range_bytes] = crate::memory::regions::taken_now();
    tracing::debug!(
        "  write-combined heap, buffers the GPU writes per frame: taken {:.1} ({:.2} MB): \
         unordered-access bind without initial data {:.1} ({:.2} MB), with {:.1} ({:.2} MB), copy-destination bind \
         without {:.1} ({:.2} MB), with {:.1} ({:.2} MB); left to title memory: ring members {:.1}, readback rings \
         {:.1}, over a range the GPU owns already {:.1}; takes given back (creation \
         failed) {:.1}; candidates with no resource registered {:.1}; found at the take: other buffers' registrations \
         over it {:.1}, with a host copy made {:.1}; uploads from title memory to the copies: first (initial data, or \
         a write before the copy) {:.1} ({:.2} MB), at a write lock's close {:.1} ({:.2} MB), with no upload buffer \
         {:.1}; write locks on taken buffers opened {:.1}, closed {:.1}, closed with no buffer registered {:.1}; \
         released {:.1}; read locks on taken buffers since the start {} (expected 0); creations over a taken buffer whose release was \
         not seen since the start {} (expected 0); now {} taken ranges ({:.1} MB), \
         {} copies holding {:.1} MB of the card's memory (the first uploads, the taken ranges and the copies include \
         the readback objects of both heaps); ring members of the rings whose members are taken (the \
         shallow-water rings, the ray-tracing instance rings, ring 14AB1A5A8+0x10, the per-view record writer's ring, ring 1498FB580) \
         taken since the start {} ({:.2} MB), now {} live",
        taken as f64 / frames,
        taken_bytes as f64 / 1e6 / frames,
        wper(TAKEN),
        wmb(TAKEN_BYTES),
        wper(TAKEN + 1),
        wmb(TAKEN_BYTES + 1),
        wper(TAKEN + 2),
        wmb(TAKEN_BYTES + 2),
        wper(TAKEN + 3),
        wmb(TAKEN_BYTES + 3),
        wper(LEFT + Left::Ring as usize),
        wper(LEFT + Left::Readback as usize),
        wper(LEFT + Left::Overlap as usize),
        wper(FAILED),
        wper(UNREGISTERED),
        wper(STALE_ENTRIES),
        wper(STALE_COPIES),
        up[0] as f64 / frames,
        up[1] as f64 / 1e6 / frames,
        up[2] as f64 / frames,
        up[3] as f64 / 1e6 / frames,
        up[4] as f64 / frames,
        wper(TAKEN_LOCKS),
        wper(TAKEN_UNLOCKS),
        wper(TAKEN_UNLOCKS_LOST),
        wper(TAKEN_RELEASED),
        READ_LOCKS_TAKEN.load(Relaxed),
        STALE_TAKES.load(Relaxed),
        ranges,
        range_bytes as f64 / 1e6,
        copies,
        copy_bytes as f64 / 1e6,
        TAKEN_RINGS.load(Relaxed),
        TAKEN_RING_BYTES.load(Relaxed) as f64 / 1e6,
        registry().values().filter(|b| b.taken && b.ring).count(),
    );
    check::report(frames);
    let mut top: Vec<(usize, usize, u16, u64, String)> = registry()
        .iter()
        .filter(|(_, b)| b.taken && b.lock_uploads > 0)
        .map(|(&m, b)| (m, b.len, b.bind, b.lock_uploads, crate::diag::title_writers::chain_text(&b.chain)))
        .collect();
    if !top.is_empty() {
        top.sort_by(|a, b| b.3.cmp(&a.3));
        let total = top.len();
        top.truncate(10);
        let rows: Vec<String> = top
            .iter()
            .map(|(m, len, bind, n, chain)| format!("{m:#x} {len} bytes bind {bind:#x}: {n}, created by {chain}"))
            .collect();
        tracing::debug!(
            "  write-combined heap, taken buffers now live sent up whole at write locks' close since their creation \
             ({total} buffers; the 10 most): {}",
            rows.join("; ")
        );
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) mod check {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::{inside, open, registry};

    static CHECKS: AtomicU64 = AtomicU64::new(0);
    static CHECK_BYTES: AtomicU64 = AtomicU64::new(0);
    static CHANGED: AtomicU64 = AtomicU64::new(0);
    static UNREADABLE: AtomicU64 = AtomicU64::new(0);

    fn read(memory: usize, len: usize) -> Option<u64> {
        let mut bytes = vec![0u8; len];
        if !crate::host::read_title(memory as *const u8, &mut bytes) {
            return None;
        }
        CHECK_BYTES.fetch_add(len as u64, Relaxed);
        Some(crate::memory::buffer_objects::check::hash(&bytes))
    }

    fn locked(memory: usize, len: usize) -> bool {
        inside(&open(), memory, memory + len, |v| v.end) > 0
    }

    pub(super) fn now(memory: usize) {
        let Some((len, events)) =
            registry().get(&memory).filter(|b| b.taken && b.ring).map(|b| (b.len, b.write_locks + b.lock_uploads))
        else {
            return;
        };
        let sum = read(memory, len);
        if sum.is_none() {
            UNREADABLE.fetch_add(1, Relaxed);
        }
        if let Some(b) = registry().get_mut(&memory) {
            b.check = Some((events, sum));
        }
    }

    pub(crate) fn sweep() {
        let todo: Vec<(usize, usize, u64, u64)> = registry()
            .iter()
            .filter(|(_, b)| b.taken && b.ring)
            .filter_map(|(&m, b)| match b.check {
                Some((events, Some(kept))) => Some((m, b.len, events, kept)),
                _ => None,
            })
            .collect();
        for (memory, len, events, kept) in todo {
            if locked(memory, len) {
                continue;
            }
            let sum = read(memory, len);
            CHECKS.fetch_add(1, Relaxed);
            let same = registry().get(&memory).is_some_and(|b| b.write_locks + b.lock_uploads == events);
            if !same || locked(memory, len) {
                continue;
            }
            if sum.is_some_and(|sum| sum != kept) {
                changed(memory);
            }
        }
    }

    fn changed(memory: usize) {
        CHANGED.fetch_add(1, Relaxed);
        let Some((len, bind, chain)) = registry().get(&memory).map(|b| (b.len, b.bind, b.chain)) else { return };
        now(memory);
        static SAID: std::sync::Mutex<Vec<[u64; crate::diag::title_writers::DEPTH]>> = std::sync::Mutex::new(Vec::new());
        let first = {
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            let first = !said.contains(&chain);
            if first {
                said.push(chain);
            }
            first
        };
        if first {
            tracing::warn!(
                address = format_args!("{memory:#x}"),
                size = len,
                bind = format_args!("{bind:#x}"),
                created_by = crate::diag::title_writers::chain_text(&chain),
                "write-combined heap: a ring member the GPU owns changed in title memory with no event of the title's \
                 (a CPU write with no lock; said once per creation chain; counted)"
            );
        }
    }

    pub(super) fn report(frames: f64) {
        tracing::debug!(
            "  write-combined heap, taken ring members checked per frame: {:.1} hashed \
             again ({:.2} MB read for hashes in all); since the start {} whose title bytes changed with no event (expected \
             0), {} hashes not taken (bytes not readable)",
            CHECKS.swap(0, Relaxed) as f64 / frames,
            CHECK_BYTES.swap(0, Relaxed) as f64 / 1e6 / frames,
            CHANGED.load(Relaxed),
            UNREADABLE.load(Relaxed),
        );
    }
}
