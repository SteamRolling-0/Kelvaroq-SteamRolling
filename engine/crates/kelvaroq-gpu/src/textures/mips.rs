// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::*;

use crate::submission::descriptor::View;
use crate::textures::events::{Hosted, Shape};
use crate::textures::volume;

mod kept_limit;
mod late;
mod publication;
pub use late::{init_stream_diagnostics, stream_diagnostics_enabled};
#[path = "mips/timing.rs"]
pub(crate) mod timing;

mod apart;
pub(in crate::textures) mod evacuation;
pub(crate) mod grace;
mod kept_scan;
mod returns;

pub const HANDLE: u64 = 1 << 62;

pub const fn is_handle(value: u64) -> bool {
    value & HANDLE != 0
}

const INDEX_BITS: u32 = 24;
const GENERATION_BITS: u32 = 16;
pub(crate) const RECORD_BITS: u32 = INDEX_BITS + GENERATION_BITS;
const RECORD_MASK: u64 = (1 << RECORD_BITS) - 1;

fn handle_of(index: u32, generation: u16) -> u64 {
    HANDLE | u64::from(generation) << INDEX_BITS | u64::from(index)
}

fn parts(value: u64) -> Option<(u32, u16)> {
    if !is_handle(value) || value & !(HANDLE | RECORD_MASK) != 0 {
        return None;
    }
    Some(((value & ((1 << INDEX_BITS) - 1)) as u32, (value >> INDEX_BITS) as u16))
}

pub(crate) fn to_record(value: u64) -> u64 {
    match parts(value) {
        Some(_) => value & RECORD_MASK,
        None => value & ((1 << INDEX_BITS) - 1),
    }
}

pub(crate) fn from_record(bits: u64) -> u64 {
    HANDLE | bits & RECORD_MASK
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Whole,
    InPlace,
}

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub kind: Kind,
    pub texinfo: usize,
    pub class: u64,
    pub desc: [u32; 14],
    pub first: u32,
    pub size: u64,
    pub cpu_read: bool,
    pub shifted: bool,
    pub content: Option<Content>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Content {
    pub path: u32,
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Name {
    path: u32,
    index: u32,
    first: u32,
}

struct Change {
    id: u64,
    first: u32,
    new: (u32, u32),
    shape: Option<Arc<Shape>>,
    hosted: Option<Arc<Hosted>>,
    open: u32,
    issued: bool,
    done: BTreeSet<(u32, u32)>,
    name: Option<Name>,
    found: bool,
}

struct Record {
    range: Range,
    key: [u32; 14],
    shown: Option<(u32, Arc<Shape>, Arc<Hosted>)>,
    shown_name: Option<Name>,
    shown_whole: bool,
    target: u32,
    changes: VecDeque<Change>,
    next_change: u64,
    cpu_slices: BTreeMap<u32, Vec<u8>>,
    cpu_image: Option<CpuImage>,
    loaded: Option<Box<Loading>>,
}

struct Buffer {
    handle: u64,
    change: Option<u64>,
    offset: u64,
    memory: Arc<Memory>,
    landed: BTreeMap<usize, usize>,
    covered: usize,
    failed: bool,
}

struct Memory {
    at: *mut u8,
    len: usize,
}

unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}

impl Memory {
    fn zeroed(len: usize) -> Arc<Memory> {
        Memory::of(vec![0u8; len])
    }

    fn asked(len: usize) -> Option<Arc<Memory>> {
        crate::memory::commit::zeroed_within(len, "a mip read's buffer", READ_MOST).map(Memory::of)
    }

    fn of(bytes: Vec<u8>) -> Arc<Memory> {
        let len = bytes.len();
        let at = Box::into_raw(bytes.into_boxed_slice()).cast::<u8>();
        Arc::new(Memory { at, len })
    }

    unsafe fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(self.at, self.len)) });
    }
}

pub struct Hold {
    memory: Arc<Memory>,
    from: usize,
    len: usize,
    read: late::Read,
}

struct Slot {
    generation: u16,
    record: Option<Record>,
}

#[derive(Default)]
struct Mips {
    slots: Vec<Slot>,
    evacuation_start: usize,
    free: VecDeque<u32>,
    buffers: BTreeMap<usize, Buffer>,
    store: Store,
}

static MIPS: RwLock<Option<Mips>> = RwLock::new(None);

pub(crate) fn session_counts() -> Option<(usize, usize, u64, usize)> {
    let counts = |mips: &Option<Mips>| {
        mips.as_ref().map_or((0, 0, 0, 0), |m| {
            let s = &m.store;
            (s.by_name.len(), s.kept.len(), s.kept_bytes, s.going.len())
        })
    };
    if read_lock() {
        MIPS.try_read().ok().map(|g| counts(&g))
    } else {
        MIPS.try_write().ok().map(|g| counts(&g))
    }
}

fn read_lock() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| read_lock_of(std::env::var("KELVAROQ_MIPS_READ_LOCK").ok().as_deref()))
}

fn read_lock_of(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn with_mips_read<R>(f: impl FnOnce(&Mips) -> R) -> R {
    with_mips_read_as(read_lock(), f)
}

fn with_mips_read_as<R>(shared: bool, f: impl FnOnce(&Mips) -> R) -> R {
    if !shared {
        return with_mips(|m| f(m));
    }
    {
        let g = crate::diag::lock_waits::read(crate::diag::lock_waits::Lock::Mips, &MIPS);
        if let Some(m) = g.as_ref() {
            #[cfg(debug_assertions)]
            let noted = AHEAD.with_borrow(Vec::len);
            let r = f(m);
            #[cfg(debug_assertions)]
            assert_eq!(AHEAD.with_borrow(Vec::len), noted, "a read of the handles' map noted a texture to make");
            return r;
        }
    }
    with_mips(|m| f(m))
}

fn with_mips<R>(f: impl FnOnce(&mut Mips) -> R) -> R {
    let r = {
        let mut g = crate::diag::lock_waits::write(crate::diag::lock_waits::Lock::Mips, &MIPS);
        let m = g.get_or_insert_with(Mips::default);
        let r = f(m);
        STORE_SEEN.store(m.store.seen(), std::sync::atomic::Ordering::Release);
        KEPT_BYTES.store(m.store.kept_bytes, std::sync::atomic::Ordering::Release);
        r
    };
    made_ahead();
    r
}

fn try_with_mips<R>(f: impl FnOnce(&mut Mips) -> R) -> Option<R> {
    let r = {
        let mut g = match MIPS.try_write() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        let m = g.get_or_insert_with(Mips::default);
        let r = f(m);
        STORE_SEEN.store(m.store.seen(), std::sync::atomic::Ordering::Release);
        KEPT_BYTES.store(m.store.kept_bytes, std::sync::atomic::Ordering::Release);
        r
    };
    made_ahead();
    Some(r)
}

static KEPT_BYTES: AtomicU64 = AtomicU64::new(0);

fn kept_unlocked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| kept_unlocked_of(std::env::var("KELVAROQ_MIPS_KEPT_UNLOCKED").ok().as_deref()))
}

fn kept_unlocked_of(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

static LOOK_LEFT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static LOOKS_LEFT: AtomicU64 = AtomicU64::new(0);

static STORE_SEEN: AtomicU64 = AtomicU64::new(0);

fn look_once() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_MIP_LOOK_ONCE").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "mip handles: the store's look at the card's memory takes the handles' lock {} \
             (KELVAROQ_MIP_LOOK_ONCE{})",
            if on { "only on the submissions where it has something to do: once a frame" } else { "at every submission" },
            if on { "=0: at every submission, as before" } else { "=0" }
        );
        on
    })
}

fn look_skips(seen: u64, frame: u64, draining: bool) -> bool {
    if seen & 1 == 1 { seen >> 1 == frame } else { !draining }
}

fn textures_ahead() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_TEXTURES_AHEAD").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "mip handles: the textures queued for the next drain are made ahead by the thread that queued them, off the              submitting thread; one that cannot be made is left to the drain (KELVAROQ_TEXTURES_AHEAD=0: all by the drain,              as before)"
        );
        on
    })
}

thread_local! {
    static AHEAD: std::cell::RefCell<Vec<Arc<Hosted>>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn ahead(hosted: &Arc<Hosted>) {
    if textures_ahead() && hosted.made().is_none() && !hosted.unmade() {
        AHEAD.with_borrow_mut(|a| a.push(hosted.clone()));
    }
}

fn made_ahead() {
    let noted = AHEAD.with_borrow_mut(std::mem::take);
    for hosted in &noted {
        hosted.make_ahead();
    }
    AHEAD.with_borrow_mut(|a| {
        if a.is_empty() {
            let mut noted = noted;
            noted.clear();
            *a = noted;
        }
    });
}

static BUFFERS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
pub(crate) struct UploadCopy {
    pub(crate) subresource: u32,
    pub(crate) z: u32,
    pub(crate) footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
}

pub(crate) enum Op {
    Upload { into: Arc<Hosted>, buffer: ID3D12Resource, copies: Vec<UploadCopy> },
    Copy { from: Arc<Hosted>, into: Arc<Hosted>, subresources: Vec<(u32, u32)> },
    Shows { handle: u64, change: Option<u64>, hosted: Arc<Hosted> },
}
unsafe impl Send for Op {}

static OPS: Mutex<Vec<Op>> = Mutex::new(Vec::new());

fn queue(ops: impl IntoIterator<Item = Op>) {
    OPS.lock().unwrap_or_else(|e| e.into_inner()).extend(ops);
}

pub(crate) fn take() -> Vec<Op> {
    std::mem::take(&mut *OPS.lock().unwrap_or_else(|e| e.into_inner()))
}

fn record(m: &mut Mips, handle: u64) -> Result<&mut Record, usize> {
    record_in(&mut m.slots, handle)
}

fn record_ref(m: &Mips, handle: u64) -> Result<&Record, usize> {
    let (index, generation) = parts(handle).ok_or(UNKNOWN)?;
    let slot = m.slots.get(index as usize).ok_or(UNKNOWN)?;
    if generation == 0 {
        return Err(UNKNOWN);
    }
    if slot.generation != generation {
        return Err(STALE);
    }
    slot.record.as_ref().ok_or(STALE)
}

fn record_in(slots: &mut [Slot], handle: u64) -> Result<&mut Record, usize> {
    let (index, generation) = parts(handle).ok_or(UNKNOWN)?;
    let slot = slots.get_mut(index as usize).ok_or(UNKNOWN)?;
    if generation == 0 {
        return Err(UNKNOWN);
    }
    if slot.generation != generation {
        return Err(STALE);
    }
    slot.record.as_mut().ok_or(STALE)
}

fn open_change(store: &mut Store, r: &mut Record, first: u32, new: (u32, u32)) {
    let shape = crate::textures::events::handle_shape(&r.key, first);
    let name = r.range.content.filter(|_| !r.range.cpu_read).map(|c| Name { path: c.path, index: c.index, first });
    let found = match (&shape, name) {
        (Some(_), Some(name)) => store.find(name, &r.key, r.range.texinfo),
        _ => None,
    };
    let (hosted, found) = match found {
        Some(hosted) => (Some(hosted), true),
        None => (shape.as_deref().and_then(Hosted::for_handle), false),
    };
    if shape.is_none() {
        premise(PLACE, || {
            format!(
                "the layout library knows no console layout of texinfo {:#x}'s description (class {:#x}): its levels \
                 are not uploaded",
                r.range.texinfo, r.range.class
            )
        });
    }
    let id = r.next_change;
    r.next_change += 1;
    r.target = first;
    r.changes.push_back(Change {
        id,
        first,
        new,
        shape,
        hosted,
        open: 0,
        issued: false,
        done: BTreeSet::new(),
        name,
        found,
    });
}

fn levels_of(r: &Record) -> u32 {
    crate::textures::events::handle_shape(&r.key, 0).map_or(0, |s| s.layout().desc.mips)
}

pub fn hand_out(range: &Range) -> u64 {
    add(if range.kind == Kind::Whole { HANDED_WHOLE } else { HANDED_IN_PLACE }, 1);
    let key = crate::textures::resource::placed_desc_key(&range.desc);
    if range.content.is_none() && !range.cpu_read {
        let texinfo = range.texinfo;
        premise(KEPT_UNNAMED, || format!("texinfo {texinfo:#x} handed out with no name: its textures are not kept"));
    }
    let mut record = Record {
        range: *range,
        key,
        shown: None,
        shown_name: None,
        shown_whole: false,
        target: range.first,
        changes: VecDeque::new(),
        next_change: 0,
        cpu_slices: BTreeMap::new(),
        cpu_image: None,
        loaded: None,
    };
    let mips = levels_of(&record);
    with_mips(|m| {
        open_change(&mut m.store, &mut record, range.first, (range.first, mips.max(range.first)));
        let handle = insert(m, record);
        if handle != HANDLE {
            timing::requested(handle, 0, range.texinfo, range.content.map(|c| (c.path, c.index)), range.first);
            if stream_diagnostics_enabled() && let Ok(r) = record_in(&mut m.slots, handle) {
                late::requested(handle, r);
            }
        }
        handle
    })
}

fn insert(m: &mut Mips, record: Record) -> u64 {
    let index = match m.free.pop_front() {
        Some(i) => i,
        None if m.slots.len() < 1 << INDEX_BITS => {
            m.slots.push(Slot { generation: 1, record: None });
            m.slots.len() as u32 - 1
        }
        None => {
            premise(UNKNOWN, || "every handle index is in use: a handle of no record is handed out".into());
            let_go(&mut m.store, &record);
            return HANDLE;
        }
    };
    let slot = &mut m.slots[index as usize];
    slot.record = Some(record);
    handle_of(index, slot.generation)
}

fn mip_record(m: &mut Mips, handle: u64) -> Result<&mut Record, usize> {
    record(m, handle).and_then(|r| if r.loaded.is_some() { Err(OTHER_KIND) } else { Ok(r) })
}

fn mip_record_ref(m: &Mips, handle: u64) -> Result<&Record, usize> {
    record_ref(m, handle).and_then(|r| if r.loaded.is_some() { Err(OTHER_KIND) } else { Ok(r) })
}

fn free(m: &mut Mips, handle: u64) {
    let Some((index, _)) = parts(handle) else { return };
    let Some(slot) = m.slots.get_mut(index as usize) else { return };
    slot.record = None;
    slot.generation = slot.generation.wrapping_add(1).max(1);
    m.free.push_back(index);
    crate::textures::events::handle_released(handle);
}

pub fn set_levels(handle: u64, first: u32) {
    with_mips(|m| {
        if let Err(kind) = mip_record(m, handle).map(|_| ()) {
            return premise(kind, || format!("set_levels({handle:#x}, {first})"));
        }
        let Ok(r) = record_in(&mut m.slots, handle) else { return };
        let before = publication::baseline(
            r.target, r.shown.as_ref().map(|s| s.0), r.shown_whole, !r.changes.is_empty(),
        );
        let change = r.next_change;
        let texinfo = r.range.texinfo;
        let content = r.range.content.map(|c| (c.path, c.index));
        add(if first < before { GROWN } else { SHRUNK }, 1);
        open_change(&mut m.store, r, first, (first, before.max(first)));
        timing::requested(handle, change, texinfo, content, first);
        late::requested(handle, r);
    });
}

pub fn wants_reads(handle: u64) -> bool {
    with_mips_read(|m| match mip_record_ref(m, handle) {
        Ok(r) => !r.changes.back().is_some_and(|c| !c.issued && c.found),
        Err(_) => true,
    })
}

pub fn not_read(len: u64) {
    add(READS_SAVED, 1);
    add(READ_BYTES_SAVED, len);
}

fn read_refuse_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_MIP_READ_REFUSE").map_or(true, |v| v.trim() != "0"))
}

const READ_MOST: std::time::Duration = std::time::Duration::from_secs(2);

static READS_REFUSED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub fn reads_refused() -> (u64, u64) {
    (READS_REFUSED[0].load(Relaxed), READS_REFUSED[1].load(Relaxed))
}

pub fn read_into(handle: u64, offset: u64, len: u64) -> Option<*mut u8> {
    if len == 0 {
        return Some(std::ptr::NonNull::<u8>::dangling().as_ptr());
    }
    add(READS, 1);
    add(READ_BYTES, len);
    let asked = if read_refuse_on() {
        let Some(memory) = Memory::asked(len as usize) else {
            READS_REFUSED[0].fetch_add(1, Relaxed);
            READS_REFUSED[1].fetch_add(len, Relaxed);
            premise(UNLANDED, || {
                format!(
                    "a read of {len:#x} bytes into handle {handle:#x}: its buffer refused for the commit after the \
                     give-back, the read not made, its levels not uploaded (KELVAROQ_MIP_READ_REFUSE)"
                )
            });
            return None;
        };
        Some(memory)
    } else {
        None
    };
    Some(with_mips(|m| {
        let change = match mip_record(m, handle) {
            Err(kind) => {
                premise(kind, || format!("read_into({handle:#x}, {offset:#x}, {len:#x})"));
                None
            }
            Ok(r) => {
                if offset.saturating_add(len) > r.range.size {
                    let size = r.range.size;
                    premise(PLACE, || {
                        format!("a read {offset:#x}+{len:#x} of handle {handle:#x} runs past its range of {size:#x} bytes")
                    });
                }
                match r.changes.back_mut().filter(|c| !c.issued) {
                    Some(c) if c.found => {
                        premise(KEPT_READ, || {
                            format!("read_into({handle:#x}, {offset:#x}, {len:#x}) of a change answered from the store")
                        });
                        None
                    }
                    Some(c) => {
                        c.open += 1;
                        timing::read_begin(handle, c.id);
                        Some(c.id)
                    }
                    None => {
                        premise(NO_CHANGE, || format!("read_into({handle:#x}, {offset:#x}, {len:#x}) with no change open"));
                        None
                    }
                }
            }
        };
        let memory = asked.unwrap_or_else(|| Memory::zeroed(len as usize));
        let at = memory.at;
        m.buffers.insert(
            at as usize,
            Buffer { handle, change, offset, memory, landed: BTreeMap::new(), covered: 0, failed: false },
        );
        BUFFERS.fetch_add(1, Relaxed);
        at
    }))
}

pub fn issued(handle: u64) {
    with_mips(|m| {
        if let Err(kind) = mip_record(m, handle).map(|_| ()) {
            return premise(kind, || format!("issued({handle:#x})"));
        }
        let Ok(r) = record_in(&mut m.slots, handle) else { return };
        match r.changes.iter_mut().rev().find(|c| !c.issued) {
            Some(c) => {
                c.issued = true;
                if c.found || c.open == 0 {
                    timing::read_end(handle, c.id);
                }
            }
            None => return premise(NO_CHANGE, || format!("issued({handle:#x}) with no change open")),
        }
        advance(&mut m.store, handle, r);
    });
}

pub fn reads_pending(handle: u64) -> bool {
    with_mips_read(|m| match mip_record_ref(m, handle) {
        Ok(r) => r.changes.iter().any(|c| c.open > 0),
        Err(kind) => {
            premise(kind, || format!("reads_pending({handle:#x})"));
            false
        }
    })
}

pub fn release(handle: u64) {
    with_mips(|m| {
        let pending = match mip_record(m, handle) {
            Ok(r) => r.changes.iter().any(|c| c.open > 0),
            Err(kind) => return premise(kind, || format!("release({handle:#x})")),
        };
        if pending {
            premise(UNLANDED, || format!("handle {handle:#x} released with reads still to land (dropped as they land)"));
        }
        add(RELEASED, 1);
        if let Ok(r) = record_in(&mut m.slots, handle) {
            let_go(&mut m.store, r);
        }
        timing::released(handle);
        free(m, handle);
    });
}

fn let_go(store: &mut Store, r: &Record) {
    for c in r.changes.iter().filter(|c| c.found) {
        if let (Some(name), Some(hosted)) = (c.name, &c.hosted) {
            store.release(name, hosted);
        }
    }
    if let (Some(name), Some((_, _, hosted))) = (r.shown_name, &r.shown) {
        store.release(name, hosted);
    }
}

/// # Safety
/// `resource` and `desc` are readable for the call; `slot` is a descriptor
/// slot the title owns, or 0.
pub unsafe extern "system" fn view(resource: *const [u32; 14], desc: *const [u32; 16], slot: u64) {
    if resource.is_null() || desc.is_null() {
        premise(UNKNOWN, || "a view of a handle with no description".into());
        return;
    }
    let (resource, desc) = unsafe { (resource.read_unaligned(), desc.read_unaligned()) };
    let (resource, desc) = crate::submission::descriptor::placed_read(false, resource, desc);
    view_of(&resource, &desc, slot, false);
}

pub(crate) fn view_of(resource: &[u32; 14], desc: &[u32; 16], slot: u64, via_device: bool) {
    let _zone = kelvaroq_tracy::zone_fine!("mips: a view of a handle");
    let handle = u64::from(desc[10]) | u64::from(desc[11]) << 32;
    add(if via_device { VIEWS_DEVICE } else { VIEWS }, 1);
    let first = crate::textures::resource::first_mip(desc);
    with_mips_read(|m| match record_ref(m, handle) {
        Err(kind) => premise(kind, || format!("a view of {handle:#x} at slot {slot:#x}")),
        Ok(r) => {
            if crate::textures::resource::placed_desc_key(resource) != r.key {
                let (texinfo, class) = (r.range.texinfo, r.range.class);
                premise(OTHER_DESC, || {
                    format!(
                        "a view of handle {handle:#x} (texinfo {texinfo:#x}, class {class:#x}) with description \
                         {resource:x?}, not the handle's {:x?}",
                        r.key
                    )
                });
            }
            if let Some((shown, ..)) = r.shown
                && first < shown
                && r.changes.iter().any(|c| c.first <= first)
            {
                premise(UNLANDED, || {
                    format!("a view of handle {handle:#x} from level {first}, whose reads have not all landed (shown from {shown})")
                });
            }
        }
    });
    if slot != 0 {
        crate::submission::descriptor::write_mip_view(slot, View::Placed(false, *resource, *desc));
    }
}

pub enum Destination {
    Title,
    Buffer(Hold),
    Refused,
}

pub fn destination(at: usize, len: usize) -> Destination {
    if is_handle(at as u64) {
        premise(OUTSIDE, || format!("a read names {at:#x}+{len:#x}: a handle, as its destination"));
        return Destination::Refused;
    }
    if BUFFERS.load(Relaxed) == 0 {
        return Destination::Title;
    }
    let end = at.saturating_add(len);
    let found = with_mips_read(|m| {
        let before = m.buffers.range(..=at).next_back().filter(|&(&a, b)| a + b.memory.len > at);
        let after = m.buffers.range(at..end).next().filter(|&(&a, _)| a > at);
        match (before, after) {
            (Some((&a, b)), None) if end <= a + b.memory.len => {
                Some(Destination::Buffer(Hold {
                    memory: b.memory.clone(),
                    from: at - a,
                    len,
                    read: late::Read::new(b.handle, b.change),
                }))
            }
            (None, None) => Some(Destination::Title),
            _ => None,
        }
    });
    found.unwrap_or_else(|| {
        premise(OUTSIDE, || format!("a read into {at:#x}+{len:#x} runs past a mip handle's buffer"));
        Destination::Refused
    })
}

fn cover(landed: &mut BTreeMap<usize, usize>, from: usize, to: usize) -> (usize, bool) {
    let joined: Vec<(usize, usize)> =
        landed.range(..=to).rev().take_while(|&(_, &end)| end >= from).map(|(&s, &e)| (s, e)).collect();
    let (mut start, mut end, mut before, mut twice) = (from, to, 0, false);
    for (s, e) in joined {
        landed.remove(&s);
        twice |= s < to && e > from;
        before += e - s;
        start = start.min(s);
        end = end.max(e);
    }
    landed.insert(start, end);
    (end - start - before, twice)
}

pub fn landed(into: Destination, ok: bool) {
    let Destination::Buffer(hold) = into else { return };
    if hold.len == 0 {
        return;
    }
    struct Work {
        id: u64,
        shape: Arc<Shape>,
        hosted: Arc<Hosted>,
        new: (u32, u32),
        cpu: bool,
        image: Image,
    }
    type Image = Option<(Option<kelvaroq_formats::texture::Layout>, u32)>;
    let complete = with_mips(|m| {
        let start = hold.memory.at as usize;
        let (from, len) = (hold.from, hold.len);
        let Some(b) = m.buffers.get_mut(&start) else {
            premise(OUTSIDE, || {
                format!("a request of {len:#x} bytes at {from:#x} of a buffer at {start:#x} landed after all its bytes had")
            });
            return None;
        };
        let size = b.memory.len;
        if from + len > size {
            let handle = b.handle;
            premise(OUTSIDE, || {
                format!("a request of {len:#x} bytes at {from:#x} of handle {handle:#x}'s buffer of {size:#x} runs past it")
            });
            return None;
        }
        let (added, twice) = cover(&mut b.landed, from, from + len);
        b.covered += added;
        b.failed |= !ok;
        if twice {
            let handle = b.handle;
            premise(OUTSIDE, || {
                format!(
                    "a request of {len:#x} bytes at {from:#x} of handle {handle:#x}'s buffer of {size:#x} brings bytes \
                     that had landed (requests that overlap): counted once"
                )
            });
        }
        if b.covered < size {
            return None;
        }
        let b = m.buffers.remove(&start)?;
        BUFFERS.fetch_sub(1, Relaxed);
        let handle = b.handle;
        if b.failed {
            premise(UNLANDED, || format!("a read into handle {handle:#x}'s buffer failed: its levels are not uploaded"));
        }
        let Ok(r) = record_in(&mut m.slots, handle) else { return None };
        let id = b.change?;
        if b.failed {
            late::failed(handle, id);
        }
        let cpu = r.range.cpu_read;
        let c = r.changes.iter_mut().find(|c| c.id == id)?;
        if let (Some(shape), Some(hosted), false) = (c.shape.clone(), c.hosted.clone(), b.failed) {
            let image = (r.range.shifted && c.first > 0).then(|| (shifted_layout(&r.key, c.first), c.first));
            return Some((b, Work { id, shape, hosted, new: c.new, cpu, image }));
        }
        c.open -= 1;
        if c.open == 0 {
            timing::read_end(handle, id);
        }
        advance(&mut m.store, handle, r);
        None
    });
    let Some((b, Work { id, shape, hosted, new, cpu, image })) = complete else { return };
    let handle = b.handle;
    let image = match image {
        Some((Some(layout), first)) => Some((layout, first)),
        Some((None, first)) => {
            premise(PLACE, || {
                format!(
                    "the layout library knows no console layout of handle {handle:#x}'s description shifted to level \
                     {first}: its read is detiled by the full one"
                )
            });
            None
        }
        None => None,
    };
    let bytes = unsafe { b.memory.bytes() };
    let d = detile(&shape, &hosted, new, b.offset, bytes, Source::Read { cpu }, image.as_ref());
    if d.misplaced {
        let (offset, size) = (b.offset, b.memory.len);
        premise(PLACE, || {
            format!(
                "a read {offset:#x}+{size:#x} of handle {handle:#x} does not hold whole the levels {}..{} it brings where \
                 the layout puts them (size {:#x}, slice size {:#x}, {} slices, {:?}, thick {}, {} samples): what it \
                 does not hold whole is not uploaded",
                new.0,
                new.1,
                shape.layout().size,
                shape.layout().slice_size,
                shape.layout().slices,
                shape.layout().desc.dimension,
                shape.layout().thick,
                shape.layout().desc.samples,
            )
        });
    }
    drop(b);
    with_mips(|m| {
        let Ok(r) = record_in(&mut m.slots, handle) else { return };
        if let Some(upload) = d.upload {
            queue([upload]);
        }
        for (slice, image) in d.cpu {
            r.cpu_slices.insert(slice, image);
        }
        if r.range.cpu_read && r.cpu_image.is_none() {
            r.cpu_image = cpu_image_of(r, &shape);
        }
        let Some(c) = r.changes.iter_mut().find(|c| c.id == id) else { return };
        c.done.extend(d.done);
        c.open -= 1;
        if c.open == 0 {
            timing::read_end(handle, id);
        }
        advance(&mut m.store, handle, r);
    });
}

const PLACEMENT: u64 = 512;

struct Detiled {
    upload: Option<Op>,
    base: *const u8,
    done: Vec<(u32, u32)>,
    misplaced: bool,
    cpu: Vec<(u32, Vec<u8>)>,
}

fn shifted_layout(key: &[u32; 14], first: u32) -> Option<kelvaroq_formats::texture::Layout> {
    let mut k = *key;
    let width = ((u64::from(k[5]) << 32) | u64::from(k[4])) >> (first & 0x3F);
    k[4] = width as u32;
    k[5] = (width >> 32) as u32;
    k[6] >>= first & 0x1F;
    let levels = ((k[7] >> 16) as u16).wrapping_sub(first as u16);
    k[7] = (k[7] & 0xFFFF) | (u32::from(levels) << 16);
    crate::textures::resource::placed_layout(&k)
}

enum Source {
    Read { cpu: bool },
    Loaded,
}

fn subresource(shape: &Shape, hosted: &Hosted, level: u32, slice: u32) -> Option<u32> {
    let (base, held) = shape.levels();
    if level < held.max(base) {
        return None;
    }
    let d = hosted.desc();
    let mips = u32::from(d.MipLevels).max(1);
    let slices = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(d.DepthOrArraySize).max(1) };
    (level - base < mips && slice < slices).then_some(slice * mips + level - base)
}

fn footprint(d: &D3D12_RESOURCE_DESC, sub: u32) -> Option<(D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64)> {
    let host = crate::host::host()?;
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let (mut rows, mut bytes) = (0u32, 0u64);
    unsafe {
        host.device.GetCopyableFootprints(d, sub, 1, 0, Some(&mut footprint), Some(&mut rows), None, Some(&mut bytes));
    }
    (bytes != u64::MAX && bytes > 0).then_some((footprint, rows, bytes))
}

fn relocated(
    layout: &kelvaroq_formats::texture::Layout,
    slice: u32,
    offset: u64,
    len: u64,
    pieces: &[(u32, u32)],
    shift: u32,
) -> kelvaroq_formats::texture::Layout {
    let mut r = layout.clone();
    r.slices = 1;
    r.slice_size = len;
    r.size = len;
    for (level, m) in r.mips.iter_mut().enumerate() {
        let level = level as u32;
        if pieces.contains(&(level + shift, slice)) {
            m.offset = volume::span(layout, level, slice).0 - offset;
            if volume::active(layout) {
                m.depth = volume::planes(layout, level, slice).1;
            }
        } else {
            m.offset = 0;
        }
    }
    r
}

fn detile(
    shape: &Shape,
    hosted: &Arc<Hosted>,
    new: (u32, u32),
    offset: u64,
    bytes: &[u8],
    source: Source,
    image: Option<&(kelvaroq_formats::texture::Layout, u32)>,
) -> Detiled {
    let _zone = kelvaroq_tracy::zone!("mips: detile a read");
    let (stream, cpu, count) = match source {
        Source::Read { cpu } => (true, cpu, DETILED_BYTES),
        Source::Loaded => (false, false, LOADED_BYTES),
    };
    let mut d = Detiled {
        upload: None,
        base: std::ptr::null(),
        done: Vec::new(),
        misplaced: false,
        cpu: Vec::new(),
    };
    let (layout, shift) = match image {
        Some((layout, shift)) => (layout, *shift),
        None => (shape.layout(), 0),
    };
    let three_d = layout.desc.dimension == kelvaroq_formats::texture::Dimension::Tex3d;
    let len = bytes.len() as u64;
    let end = offset.saturating_add(len);
    let whole = offset == 0 && len >= layout.size;
    let volume_mips = volume::active(layout);
    let split = !whole && stream && volume_mips;
    if !whole && ((three_d && !split) || layout.desc.samples != 1) {
        d.misplaced = true;
        return d;
    }
    let mut pieces = Vec::new();
    let group_at = |n: u64| n.min(u64::from(layout.slices)) as u32;
    let window = if split {
        group_at(offset / layout.slice_size)..group_at(end.div_ceil(layout.slice_size))
    } else {
        0..layout.slices
    };
    for level in new.0.max(shift)..new.1.min(layout.desc.mips + shift) {
        let groups = if whole && three_d { 1 } else { volume::groups(layout, level - shift) };
        for slice in window.start..window.end.min(groups) {
            if whole {
                pieces.push((level, slice));
                continue;
            }
            let (a, b) = volume::span(layout, level - shift, slice);
            if a >= offset && b <= end {
                pieces.push((level, slice));
            } else if a < end && b > offset {
                d.misplaced = true;
            }
        }
    }
    if pieces.is_empty() {
        d.misplaced = true;
        return d;
    }
    let mut parts = Vec::with_capacity(pieces.len());
    let mut total = 0u64;
    for &(level, slice) in &pieces {
        let layer = if three_d { 0 } else { slice };
        let Some(sub) = subresource(shape, hosted, level, layer) else {
            d.misplaced = true;
            continue;
        };
        let Some((mut f, rows, n)) = footprint(hosted.desc(), sub) else {
            d.misplaced = true;
            continue;
        };
        total = total.next_multiple_of(PLACEMENT);
        f.Offset = total;
        if volume_mips {
            if f.Footprint.Depth != layout.count_depth_slices(level - shift) {
                d.misplaced = true;
                continue;
            }
            if split {
                f.Footprint.Depth = volume::planes(layout, level - shift, slice).1;
            }
            total += u64::from(f.Footprint.RowPitch) * u64::from(rows) * u64::from(f.Footprint.Depth);
        } else {
            total += n;
        }
        parts.push((level, slice, sub, f, rows));
    }
    if parts.is_empty() {
        return d;
    }
    let Some((buffer, at, data)) = crate::textures::events::upload_memory(total) else {
        add(NO_UPLOAD, 1);
        return d;
    };
    let mut copies = Vec::with_capacity(parts.len());
    let slices: BTreeSet<u32> = parts.iter().map(|p| p.1).collect();
    for slice in slices {
        let (r, in_layout) = if whole { (layout.clone(), slice) } else { (relocated(layout, slice, offset, len, &pieces, shift), 0) };
        let these: Vec<&(u32, u32, u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32)> =
            parts.iter().filter(|p| p.1 == slice).collect();
        let detile_parts: Vec<crate::textures::host_copies::Part> = these
            .iter()
            .map(|&&(mip, _, _, footprint, rows)| crate::textures::host_copies::Part { mip: mip - shift, slice: in_layout, footprint, rows })
            .collect();
        if !crate::textures::host_copies::detile_into(&r, bytes, data, &detile_parts) {
            add(NOT_DETILED, 1);
            continue;
        }
        for &&(level, slice, sub, f, rows) in &these {
            if whole && three_d {
                d.done.extend((0..volume::groups(layout, level - shift)).map(|group| (level, group)));
            } else {
                d.done.push((level, slice));
            }
            add(count, u64::from(f.Footprint.RowPitch) * u64::from(rows) * u64::from(f.Footprint.Depth));
            let mut f = f;
            f.Offset += at;
            let z = if split { volume::planes(layout, level - shift, slice).0 } else { 0 };
            copies.push(UploadCopy { subresource: sub, z, footprint: f });
        }
        if cpu && these.iter().any(|p| p.0 == 0) {
            let m = &layout.mips[0];
            let row_bytes = m.width as usize * layout.desc.element_bytes as usize;
            let slice_bytes = row_bytes * m.height as usize;
            let depth = if volume_mips { r.mips[0].depth } else { 1 };
            let mut image = vec![0u8; slice_bytes * depth as usize];
            if r.detile(bytes, 0, in_layout, &mut image, row_bytes, slice_bytes).is_ok() {
                if whole && volume_mips && layout.slices > 1 {
                    let group_bytes = slice_bytes * layout.block[2] as usize;
                    d.cpu.extend(image.chunks(group_bytes).enumerate().map(|(i, v)| (i as u32, v.to_vec())));
                } else {
                    d.cpu.push((slice, image));
                }
            }
        }
    }
    if !copies.is_empty() {
        d.upload = Some(Op::Upload { into: hosted.clone(), buffer, copies });
        d.base = data.wrapping_sub(at as usize).cast_const();
    }
    d
}

fn cpu_image_of(r: &mut Record, shape: &Shape) -> Option<CpuImage> {
    let layout = shape.layout();
    if (r.cpu_slices.len() as u32) < layout.slices {
        return None;
    }
    let m = layout.mips.first()?;
    let slices = std::mem::take(&mut r.cpu_slices);
    let bytes: Vec<u8> = slices.into_values().flatten().collect();
    Some(CpuImage {
        bytes: bytes.into(),
        width: layout.desc.width,
        height: layout.desc.height,
        depth: if volume::active(layout) { m.depth } else { layout.slices },
        row_bytes: m.width * layout.desc.element_bytes,
        rows: m.height,
    })
}

fn advance(store: &mut Store, handle: u64, r: &mut Record) {
    while r.changes.front().is_some_and(|c| c.issued && c.open == 0) {
        let Some(c) = r.changes.pop_front() else { break };
        complete(store, handle, r, c);
    }
}

fn resident_already(handle: u64, change: u64, hosted: &Arc<Hosted>) {
    let submission = hosted.sent_number();
    if submission != 0 {
        let in_pc = || hosted.made().is_some_and(crate::textures::heap::is_in_pc);
        timing::resident(handle, change, submission, Arc::as_ptr(hosted) as usize, in_pc);
    }
}

fn complete(store: &mut Store, handle: u64, r: &mut Record, c: Change) {
    let change = c.id;
    let (Some(shape), Some(hosted)) = (c.shape, c.hosted) else { return };
    if c.found {
        let Some(name) = c.name else { return };
        if r.shown.as_ref().is_some_and(|(_, _, h)| Arc::ptr_eq(h, &hosted)) {
            store.release(name, &hosted);
            resident_already(handle, change, &hosted);
            return;
        }
        exchange(handle, r, c.first, shape.clone(), hosted.clone(), Vec::new(), Some(change));
        if let (Some(old_name), Some((_, _, old))) = (r.shown_name, &r.shown) {
            store.release(old_name, old);
        }
        r.shown = Some((c.first, shape, hosted));
        (r.shown_name, r.shown_whole) = (Some(name), true);
        return;
    }
    let layout = shape.layout();
    let slices = if layout.desc.dimension == kelvaroq_formats::texture::Dimension::Tex3d { 1 } else { layout.slices };
    let missing = (c.new.0..c.new.1.min(layout.desc.mips))
        .flat_map(|level| (0..volume::groups(layout, level)).map(move |slice| (level, slice)))
        .filter(|p| !c.done.contains(p))
        .count();
    if missing > 0 {
        premise(PLACE, || {
            format!(
                "handle {handle:#x}: {missing} of the (level, slice) pieces of levels {}..{} it brings were in no read \
                 whole: not uploaded",
                c.new.0, c.new.1
            )
        });
    }
    if publication::keep(r.shown_whole, missing) {
        return;
    }
    if c.new.0 == c.new.1 && r.shown.as_ref().is_some_and(|(first, ..)| *first == c.first) {
        if let Some((_, _, hosted)) = &r.shown {
            resident_already(handle, change, hosted);
        }
        return;
    }
    let mut whole = missing == 0;
    let mut ops = Vec::new();
    let kept: Vec<u32> = (c.first..layout.desc.mips).filter(|l| !(c.new.0..c.new.1).contains(l)).collect();
    if !kept.is_empty() {
        match &r.shown {
            Some((_, old_shape, old)) => {
                whole &= r.shown_whole;
                let mut subresources = Vec::new();
                let mut lacking = 0;
                let mut bytes = 0;
                for &level in &kept {
                    for slice in 0..slices {
                        match (subresource(old_shape, old, level, slice), subresource(&shape, &hosted, level, slice)) {
                            (Some(from), Some(to)) => {
                                subresources.push((from, to));
                                bytes += footprint(hosted.desc(), to).map_or(0, |f| f.2);
                            }
                            _ => lacking += 1,
                        }
                    }
                }
                if lacking > 0 {
                    whole = false;
                    premise(PLACE, || format!("handle {handle:#x}: {lacking} pieces of the levels it keeps are not in its texture"));
                }
                if publication::keep(r.shown_whole, lacking) {
                    return;
                }
                add(CARD_COPIES, subresources.len() as u64);
                add(CARD_BYTES, bytes);
                if !subresources.is_empty() {
                    ops.push(Op::Copy { from: old.clone(), into: hosted.clone(), subresources });
                }
            }
            None => {
                whole = false;
                premise(PLACE, || {
                    format!("handle {handle:#x} keeps levels {kept:?} it never held (its first change brought none): not uploaded")
                });
            }
        }
    }
    exchange(handle, r, c.first, shape.clone(), hosted.clone(), ops, Some(change));
    let indexed = match c.name {
        Some(name) if whole => store.enter(name, r.key, &hosted).then_some(name),
        _ => None,
    };
    if let (Some(old_name), Some((_, _, old))) = (r.shown_name, &r.shown) {
        store.release(old_name, old);
    }
    r.shown = Some((c.first, shape, hosted));
    (r.shown_name, r.shown_whole) = (indexed, whole);
}

fn exchange(handle: u64, r: &Record, first: u32, shape: Arc<Shape>, hosted: Arc<Hosted>, mut ops: Vec<Op>, change: Option<u64>) {
    ahead(&hosted);
    ops.push(Op::Shows { handle, change, hosted: hosted.clone() });
    add(EXCHANGED, 1);
    let mut queued = OPS.lock().unwrap_or_else(|e| e.into_inner());
    crate::textures::events::handle_shows(handle, r.key, first, shape, hosted);
    queued.extend(ops);
}

#[derive(Clone, Debug)]
pub struct CpuImage {
    pub bytes: std::sync::Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub row_bytes: u32,
    pub rows: u32,
}

pub fn cpu_image(handle: u64) -> Option<CpuImage> {
    with_mips_read(|m| match mip_record_ref(m, handle) {
        Ok(r) => r.cpu_image.clone(),
        Err(kind) => {
            premise(kind, || format!("cpu_image({handle:#x})"));
            None
        }
    })
}

const GOING_FRAMES: u64 = 3;

mod dropped;

struct Stored {
    hosted: Arc<Hosted>,
    key: [u32; 14],
    users: u32,
    since: u64,
    bytes: u64,
    kept_at: std::time::Instant,
    kept_moment: u64,
    returns: u32,
    chance: bool,
}

const KEPT_RECENT: std::time::Duration = std::time::Duration::from_secs(10);

pub(crate) static SIZING_PRESSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) static SIZING_HELD_BACK: AtomicU64 = AtomicU64::new(0);
pub(crate) static SIZING_RECENT_DROPPED: AtomicU64 = AtomicU64::new(0);

static WANT_WHOLE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn want_whole_heaps(bytes: u64) {
    WANT_WHOLE.fetch_max(bytes, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Default)]
struct Store {
    by_name: HashMap<Name, Stored>,
    kept: BTreeMap<u64, Name>,
    tick: u64,
    kept_bytes: u64,
    kept_target: Option<u64>,
    kept_under: bool,
    going: VecDeque<(u64, u64, u64)>,
    looked: u64,
    emptied_at: Option<std::time::Instant>,
    spared: Option<(u64, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Undrain,
    Looked,
    Now,
}

impl Store {
    fn look(&self, frame: u64) -> Look {
        if self.kept.is_empty() {
            Look::Undrain
        } else if self.looked == frame {
            Look::Looked
        } else {
            Look::Now
        }
    }

    fn seen(&self) -> u64 {
        self.looked << 1 | u64::from(!self.kept.is_empty())
    }

    fn find(&mut self, name: Name, key: &[u32; 14], texinfo: usize) -> Option<Arc<Hosted>> {
        let Some(s) = self.by_name.get_mut(&name) else {
            add(NOT_FOUND, 1);
            returns::not_found();
            return None;
        };
        if s.key != *key {
            let other = s.key;
            premise(KEPT_OTHER_DESC, || {
                format!("{name:?} (texinfo {texinfo:#x}) asked for with description {key:x?}; the store's is of {other:x?}")
            });
            add(NOT_FOUND, 1);
            returns::not_found();
            return None;
        }
        if s.hosted.unmade() {
            add(NOT_FOUND, 1);
            returns::not_found();
            return None;
        }
        if s.users == 0 {
            if self.spared.is_some_and(|(first, last)| (first..=last).contains(&s.since)) {
                grace::reused();
            }
            self.kept.remove(&s.since);
            self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
            add(FROM_KEPT, 1);
            returns::found();
            s.returns = s.returns.saturating_add(1);
            s.chance = returns::enabled();
            if let Some(made) = s.hosted.made() {
                crate::textures::heap::kept(made, false);
            }
        } else {
            add(FROM_SHOWN, 1);
        }
        s.users += 1;
        Some(s.hosted.clone())
    }

    fn enter(&mut self, name: Name, key: [u32; 14], hosted: &Arc<Hosted>) -> bool {
        if let Some(s) = self.by_name.get(&name) {
            if s.users > 0 {
                add(NOT_INDEXED, 1);
                return false;
            }
            self.kept.remove(&s.since);
            self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
            add(SUPERSEDED, 1);
        }
        late::entered(name);
        self.by_name.insert(
            name,
            Stored {
                hosted: hosted.clone(),
                key,
                users: 1,
                since: 0,
                bytes: 0,
                kept_at: std::time::Instant::now(),
                kept_moment: crate::host::moment(),
                returns: 0,
                chance: false,
            },
        );
        true
    }

    fn release(&mut self, name: Name, hosted: &Arc<Hosted>) {
        self.release_with(
            name,
            hosted,
            || hosted.bytes(),
            Self::trim,
            kept_limit::enabled(),
        );
    }

    fn release_with(
        &mut self,
        name: Name,
        hosted: &Arc<Hosted>,
        size: impl FnOnce() -> Option<u64>,
        trim: impl FnOnce(&mut Self),
        limit: bool,
    ) {
        let Some(s) = self
            .by_name
            .get_mut(&name)
            .filter(|s| s.users > 0 && Arc::ptr_eq(&s.hosted, hosted))
        else {
            return;
        };
        s.users -= 1;
        if s.users != 0 {
            return;
        }
        let Some(bytes) = size() else {
            self.by_name.remove(&name);
            return;
        };
        if s.hosted.made().is_some_and(crate::textures::heap::is_in_pc)
            && crate::memory::card_budget::gate_on()
        {
            self.by_name.remove(&name);
            crate::memory::card_budget::add(crate::memory::card_budget::PC_NOT_KEPT, 1);
            return;
        }
        self.tick += 1;
        (s.since, s.bytes, s.kept_at, s.kept_moment) = (
            self.tick,
            bytes,
            std::time::Instant::now(),
            crate::host::moment(),
        );
        self.kept.insert(self.tick, name);
        self.kept_bytes += bytes;
        add(KEPT_ENTERED, 1);
        if let Some(made) = s.hosted.made() {
            crate::textures::heap::kept(made, true);
        }
        trim(self);
        if limit {
            self.limit_kept();
        }
    }

    fn trim(&mut self) {
        let frame = crate::submission::frame::current();
        match self.look(frame) {
            Look::Undrain => {
                crate::textures::heap::drain(&[]);
                return;
            }
            Look::Looked => return,
            Look::Now => {}
        }
        self.looked = frame;
        self.spared = None;
        let finished = crate::host::finished();
        self.going.retain(|&(started, at, _)| finished < started || frame < at + GOING_FRAMES);
        let figures = crate::memory::card_budget::figures();
        self.kept_target = figures.map(|f| f.target());
        self.kept_under = figures
            .is_some_and(|f| f.hold_recent() && !crate::memory::card_budget::pressure::over());
        let Some(f) = figures else {
            premise(KEPT_NO_BUDGET, || "the system reports no budget for the card's memory: nothing is kept".into());
            while self.drop_oldest(frame).is_some() {}
            return;
        };
        self.say_sparse_heaps();
        let going: u64 = self.going.iter().map(|g| g.2).sum();
        if crate::memory::card_budget::pressure::making_room() {
            while self.drop_oldest(frame).is_some() {}
            return;
        }
        if crate::memory::commit::margin::kept_give_way() {
            let mut dropped = 0;
            while let Some(bytes) = self.drop_oldest(frame) {
                dropped += bytes;
            }
            crate::memory::commit::margin::kept_given_way(dropped);
            return;
        }
        let k = if crate::textures::heap::tracked() { crate::memory::card_budget::drain(&f) } else { 0 };
        if k == 0 {
            crate::textures::heap::drain(&[]);
        } else {
            let order = crate::memory::card_budget::draining(crate::textures::heap::heaps_taken(), usize::MAX);
            crate::textures::heap::drain(&order[..k.min(order.len())]);
            self.drop_in_heaps(frame, &f, k, &order);
            if crate::memory::hybrid::pool_sizing() {
                let want = WANT_WHOLE.swap(0, std::sync::atomic::Ordering::Relaxed);
                self.empty_heaps(frame, &f, f.kept_asked().max(want), true);
            }
            return;
        }
        let full = crate::memory::card_budget::pressure::shedding();
        let asked = if full { f.kept_asked().max(f.reserve()) } else { f.kept_asked() };
        let recover = crate::memory::card_budget::pressure::recover_bytes();
        let asked = if recover > 0 { asked.max(f.reserve()) + recover } else { asked };
        let sizing = crate::memory::hybrid::pool_sizing();
        if sizing {
            use std::sync::atomic::Ordering::Relaxed as R;
            let pressed = f.pressed(SIZING_PRESSED.load(R)) || full || recover > 0;
            SIZING_PRESSED.store(pressed, R);
            if !pressed {
                return;
            }
        }
        if asked == 0 {
            return;
        }
        let Some([heaps, taken]) = crate::textures::heap::bytes() else { return };
        let mut free = heaps.saturating_sub(taken) + going;
        let want = WANT_WHOLE.swap(0, std::sync::atomic::Ordering::Relaxed);
        let past_cap = sizing && crate::memory::card_budget::past_cap();
        if sizing && (crate::memory::hybrid::give_back::active() || want > 0 || past_cap) {
            free += self.empty_heaps(frame, &f, asked.max(want), want > 0 || past_cap);
        }
        let hold_recent = f.hold_recent() && !crate::memory::card_budget::pressure::over();
        let cutoff = if sizing && !hold_recent && free < asked && grace::enabled() {
            self.grace_start(&f, heaps.saturating_sub(taken), want, recover)
        } else {
            None
        };
        while free < asked {
            if cutoff.is_none() && returns::enabled() {
                let by_name = &mut self.by_name;
                returns::spare_oldest(&mut self.kept, &mut self.tick, |name, since| match by_name.get_mut(name) {
                    Some(s) if s.chance => {
                        s.chance = false;
                        s.since = since;
                        true
                    }
                    _ => false,
                });
            }
            if let Some(first) = cutoff
                && self.kept.first_key_value().is_some_and(|(&at, _)| at >= first)
            {
                self.spared = Some((first, self.tick));
                grace::spared(self.kept.len());
                break;
            }
            let recent = sizing
                && self
                    .kept
                    .first_key_value()
                    .and_then(|(_, name)| self.by_name.get(name))
                    .is_some_and(|s| s.kept_at.elapsed() < KEPT_RECENT);
            if recent && hold_recent {
                SIZING_HELD_BACK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                break;
            }
            let Some(bytes) = self.drop_oldest(frame) else { break };
            if recent {
                SIZING_RECENT_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            free += bytes;
        }
    }

    fn empty_heaps(&mut self, frame: u64, f: &crate::memory::card_budget::Figures, asked: u64, for_cap: bool) -> u64 {
        if self.emptied_at.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1)) {
            return 0;
        }
        self.emptied_at = Some(std::time::Instant::now());
        let hold_recent = f.hold_recent() && !crate::memory::card_budget::pressure::over();
        let mut by_heap: HashMap<usize, (u64, Vec<u64>, bool)> = HashMap::new();
        if kept_scan::on() {
            for k in self.kept_pieces() {
                let Some((heap, bytes)) = k.piece else { continue };
                let e = by_heap.entry(heap).or_default();
                e.0 += bytes;
                e.1.push(k.since);
                e.2 |= k.recent;
            }
        } else {
            for (&since, name) in &self.kept {
                let Some(s) = self.by_name.get(name) else { continue };
                let Some((heap, bytes)) = s.hosted.made().and_then(crate::textures::heap::piece_of) else { continue };
                let e = by_heap.entry(heap).or_default();
                e.0 += bytes;
                e.1.push(since);
                e.2 |= s.kept_at.elapsed() < KEPT_RECENT;
            }
        }
        let heaps: Vec<usize> = by_heap.keys().copied().collect();
        let taken = crate::textures::heap::taken_in(&heaps);
        let whole: Vec<(u64, Vec<u64>)> = heaps
            .iter()
            .zip(taken)
            .filter_map(|(heap, taken)| {
                let (kept, since, recent) = by_heap.remove(heap)?;
                (kept == taken && !(recent && hold_recent)).then_some((kept, since))
            })
            .collect();
        let (mut dropped, mut emptied, mut textures) = (0u64, 0u64, 0u64);
        for since in crate::memory::card_budget::whole_heaps(whole, asked, crate::textures::heap::BLOCK) {
            for at in since {
                if let Some(bytes) = self.drop_kept(at, frame) {
                    dropped += bytes;
                    textures += 1;
                }
            }
            emptied += 1;
        }
        let e = &crate::memory::hybrid::give_back::EMPTIED;
        e[0].fetch_add(emptied, Relaxed);
        e[1].fetch_add(textures, Relaxed);
        e[2].fetch_add(dropped, Relaxed);
        if for_cap {
            crate::memory::card_budget::add(crate::memory::card_budget::CAP_WHOLE_HEAPS, emptied);
            crate::memory::card_budget::add(crate::memory::card_budget::CAP_WHOLE_BYTES, dropped);
        }
        dropped
    }

    fn say_sparse_heaps(&self) {
        static SAID: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        {
            let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if said.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(10))
                || !crate::textures::heap::tracked()
            {
                return;
            }
            *said = Some(std::time::Instant::now());
        }
        let mut kept: HashMap<usize, u64> = HashMap::new();
        if kept_scan::on() {
            for (heap, bytes) in self.kept_pieces().into_iter().filter_map(|k| k.piece) {
                *kept.entry(heap).or_default() += bytes;
            }
        } else {
            for name in self.kept.values() {
                if let Some((heap, bytes)) =
                    self.by_name.get(name).and_then(|s| s.hosted.made()).and_then(crate::textures::heap::piece_of)
                {
                    *kept.entry(heap).or_default() += bytes;
                }
            }
        }
        let heaps = crate::textures::heap::heaps_filled();
        let [mut n, mut live, mut kept_bytes, mut in_sparse, mut all] = [0u64; 5];
        for &(heap, taken, size) in &heaps {
            let k = kept.get(&heap).copied().unwrap_or(0).min(taken);
            all += size;
            if crate::memory::card_budget::sparse(taken - k, size) {
                n += 1;
                live += taken - k;
                kept_bytes += k;
                in_sparse += size;
            }
        }
        tracing::info!(
            "streamed heaps sparse (live textures at {} % of the heap or less): {n} of {} heaps ({} MB of {} MB), {} MB \
             live and {} MB kept in them; moving the live ones out would give back up to {} MB",
            crate::memory::card_budget::SPARSE_PCT,
            heaps.len(),
            in_sparse >> 20,
            all >> 20,
            live >> 20,
            kept_bytes >> 20,
            in_sparse.saturating_sub(live) >> 20
        );
    }

    fn drop_in_heaps(&mut self, frame: u64, f: &crate::memory::card_budget::Figures, k: usize, order: &[usize]) {
        static AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        {
            let mut at = AT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if at.is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(250)) {
                return;
            }
            *at = Some(std::time::Instant::now());
        }
        if order.is_empty() {
            return;
        }
        let hold_recent = f.hold_recent() && !crate::memory::card_budget::pressure::over();
        let mut by_heap: std::collections::HashMap<usize, Vec<u64>> = std::collections::HashMap::new();
        if kept_scan::on() {
            for k in self.kept_pieces() {
                if hold_recent && k.recent {
                    continue;
                }
                if let Some((heap, _)) = k.piece {
                    by_heap.entry(heap).or_default().push(k.since);
                }
            }
        } else {
            for (&since, name) in &self.kept {
                let Some(s) = self.by_name.get(name) else { continue };
                if hold_recent && s.kept_at.elapsed() < KEPT_RECENT {
                    continue;
                }
                if let Some((heap, _)) = s.hosted.made().and_then(crate::textures::heap::piece_of) {
                    by_heap.entry(heap).or_default().push(since);
                }
            }
        }
        let mut victims: Vec<u64> = order.iter().take(k).filter_map(|h| by_heap.remove(h)).flatten().collect();
        if victims.is_empty() {
            victims = order.iter().skip(k).find_map(|h| by_heap.remove(h)).unwrap_or_default();
        }
        let (mut n, mut bytes) = (0u64, 0u64);
        for at in victims {
            if let Some(b) = self.drop_kept(at, frame) {
                n += 1;
                bytes += b;
            }
        }
        crate::memory::card_budget::add(crate::memory::card_budget::DRAIN_DROPPED, n);
        crate::memory::card_budget::add(crate::memory::card_budget::DRAIN_DROPPED_BYTES, bytes);
    }

    fn trim_offer(&self, ms: u64, frames: u64, out: &mut Vec<crate::memory::card_budget::trim::Candidate>) {
        let mut by_heap: HashMap<usize, (u64, u64)> = HashMap::new();
        if kept_scan::on() {
            for k in self.kept_pieces() {
                let Some((heap, bytes)) = k.piece else { continue };
                let e = by_heap.entry(heap).or_default();
                e.0 += bytes;
                e.1 = e.1.max(k.moment);
            }
        } else {
            for name in self.kept.values() {
                let Some(s) = self.by_name.get(name) else { continue };
                let Some((heap, bytes)) = s.hosted.made().and_then(crate::textures::heap::piece_of) else { continue };
                let e = by_heap.entry(heap).or_default();
                e.0 += bytes;
                e.1 = e.1.max(s.kept_moment);
            }
        }
        let heaps: Vec<usize> = by_heap.keys().copied().collect();
        for (heap, taken) in heaps.iter().zip(crate::textures::heap::taken_in(&heaps)) {
            let (kept, newest) = by_heap[heap];
            if kept == taken && crate::host::long_ago(newest, ms, frames) {
                out.push(crate::memory::card_budget::trim::Candidate {
                    kind: crate::memory::card_budget::trim::Kind::KeptHeap,
                    key: [*heap as u64, kept],
                    used: newest,
                    bytes: kept,
                    held: false,
                    back: false,
                });
            }
        }
    }

    fn trim_let_go(&mut self, chosen: &[crate::memory::card_budget::trim::Candidate], frame: u64) -> [u64; 2] {
        let mut by_heap: HashMap<usize, (u64, Vec<u64>)> = HashMap::new();
        if kept_scan::on() {
            for k in self.kept_pieces() {
                let Some((heap, bytes)) = k.piece else { continue };
                if let Some(c) = chosen.iter().find(|c| c.key[0] == heap as u64)
                    && k.moment <= c.used
                {
                    let e = by_heap.entry(heap).or_default();
                    e.0 += bytes;
                    e.1.push(k.since);
                }
            }
        } else {
            for (&since, name) in &self.kept {
                let Some(s) = self.by_name.get(name) else { continue };
                let Some((heap, bytes)) = s.hosted.made().and_then(crate::textures::heap::piece_of) else { continue };
                if let Some(c) = chosen.iter().find(|c| c.key[0] == heap as u64)
                    && s.kept_moment <= c.used
                {
                    let e = by_heap.entry(heap).or_default();
                    e.0 += bytes;
                    e.1.push(since);
                }
            }
        }
        let heaps: Vec<usize> = by_heap.keys().copied().collect();
        let (mut emptied, mut dropped) = (0u64, 0u64);
        for (heap, taken) in heaps.iter().zip(crate::textures::heap::taken_in(&heaps)) {
            let (kept, since) = by_heap.remove(heap).unwrap_or_default();
            if kept != taken {
                continue;
            }
            for at in since {
                dropped += self.drop_kept_from(at, frame, true).unwrap_or(0);
            }
            emptied += 1;
        }
        [emptied, dropped]
    }

    fn drop_oldest(&mut self, frame: u64) -> Option<u64> {
        let (&since, _) = self.kept.first_key_value()?;
        self.drop_kept(since, frame)
    }

    fn drop_kept(&mut self, since: u64, frame: u64) -> Option<u64> {
        self.drop_kept_from(since, frame, false)
    }

    fn drop_kept_from(&mut self, since: u64, frame: u64, from_trim: bool) -> Option<u64> {
        let name = self.kept.remove(&since)?;
        let s = self.by_name.remove(&name)?;
        late::evicted(name, &s.key, from_trim);
        if s.returns > 0 {
            returns::returned_dropped();
        }
        self.kept_bytes = self.kept_bytes.saturating_sub(s.bytes);
        dropped::record(
            &mut self.going,
            crate::host::started(),
            frame,
            s.bytes,
            crate::diag::long_session::enabled().then(crate::host::finished),
        );
        add(DROPPED, 1);
        add(DROPPED_BYTES, s.bytes);
        crate::memory::card_budget::add(crate::memory::card_budget::KEPT_DROPPED, 1);
        crate::memory::card_budget::add(crate::memory::card_budget::KEPT_DROPPED_BYTES, s.bytes);
        Some(s.bytes)
    }
}

pub(crate) fn kept_bytes() -> u64 {
    if kept_unlocked() {
        KEPT_BYTES.load(std::sync::atomic::Ordering::Acquire)
    } else {
        with_mips(|m| m.store.kept_bytes)
    }
}

pub(crate) fn trim_offer(ms: u64, frames: u64, out: &mut Vec<crate::memory::card_budget::trim::Candidate>) {
    if crate::textures::heap::tracked() {
        with_mips(|m| m.store.trim_offer(ms, frames, out));
    }
}

pub(crate) fn trim_let_go(chosen: &[crate::memory::card_budget::trim::Candidate]) -> crate::memory::card_budget::trim::Gone {
    let frame = crate::submission::frame::current();
    let [heaps, bytes] = with_mips(|m| m.store.trim_let_go(chosen, frame));
    crate::memory::card_budget::trim::Gone { objects: heaps, bytes, retired: Vec::new() }
}

pub(crate) fn drop_kept_all() -> u64 {
    with_mips(|m| {
        let frame = crate::submission::frame::current();
        let mut dropped = 0;
        while let Some(bytes) = m.store.drop_oldest(frame) {
            dropped += bytes;
        }
        dropped
    })
}

pub(crate) fn submission() {
    if apart::submission() {
        return;
    }
    if look_once()
        && look_skips(
            STORE_SEEN.load(std::sync::atomic::Ordering::Acquire),
            crate::submission::frame::current(),
            crate::textures::heap::draining(),
        )
        && !evacuate_due()
    {
        made_ahead();
        return;
    }
    look_now(crate::host::texture_send_lean(), look);
}

fn look_now(lean: bool, look: fn(&mut Mips)) -> bool {
    if lean && !LOOK_LEFT.load(Relaxed) {
        if try_with_mips(look).is_none() {
            LOOK_LEFT.store(true, Relaxed);
            LOOKS_LEFT.fetch_add(1, Relaxed);
            made_ahead();
            return true;
        }
        return false;
    }
    LOOK_LEFT.store(false, Relaxed);
    with_mips(look);
    false
}

fn look(m: &mut Mips) {
    m.store.trim();
    evacuate(m);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn looks_left() -> u64 {
    LOOKS_LEFT.load(Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Evacuation {
    Never,
    UnderPressure,
    Always,
}

const EVACUATE_FROM: crate::memory::card_budget::trim::Tier =
    crate::memory::card_budget::trim::Tier::Steady;

fn evacuation() -> Evacuation {
    static MODE: std::sync::OnceLock<Evacuation> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = evacuation_of(std::env::var("KELVAROQ_CARD_EVACUATE").ok().as_deref());
        tracing::info!(
            ?mode,
            "mip handles: the sparse streamed heaps {} (KELVAROQ_CARD_EVACUATE{}): once a second at most, the live \
             textures of the heap with the fewest live bytes (at {} % of it or less) are copied on the card into new \
             textures placed in the other heaps' room, {} MB at most a pass, and its kept textures dropped",
            match mode {
                Evacuation::Never => "left as they are",
                Evacuation::UnderPressure => "evacuated under the card's pressure only",
                Evacuation::Always => "evacuated whatever the card's room",
            },
            match mode {
                Evacuation::Never => ": off; unset evacuates under the card's pressure, 1 always",
                Evacuation::UnderPressure => {
                    ": the VRAM trim's tier steady or higher, the demand at 70 % of the budget or more without the \
                     kept mip textures; 1 evacuates whatever the room, 0 never"
                }
                Evacuation::Always => "=1; unset evacuates under the card's pressure only",
            },
            crate::memory::card_budget::SPARSE_PCT,
            crate::memory::card_budget::EVACUATE_BYTES >> 20
        );
        mode
    })
}

fn evacuation_of(value: Option<&str>) -> Evacuation {
    match value.map(str::trim) {
        None | Some("") | Some("auto") => Evacuation::UnderPressure,
        Some("0") => Evacuation::Never,
        Some(_) => Evacuation::Always,
    }
}

fn evacuation_allowed(
    mode: Evacuation,
    trim_on: bool,
    tier: crate::memory::card_budget::trim::Tier,
) -> bool {
    match mode {
        Evacuation::Never => false,
        Evacuation::Always => true,
        Evacuation::UnderPressure => !trim_on || tier >= EVACUATE_FROM,
    }
}

fn evacuate_on() -> bool {
    evacuation() != Evacuation::Never
}

fn evacuate_now() -> bool {
    use std::sync::atomic::Ordering::Relaxed as R;
    let tier = crate::memory::card_budget::trim::tier();
    let allowed = evacuation_allowed(evacuation(), crate::memory::card_budget::trim::on(), tier);
    let held = !allowed;
    if EVACUATE_HELD.load(R) != held {
        EVACUATE_HELD.store(held, R);
        let holds = if held {
            EVACUATE_HOLDS.fetch_add(1, R) + 1
        } else {
            EVACUATE_HOLDS.load(R)
        };
        tracing::info!(
            holds,
            "mip handles: the sparse streamed heaps' evacuation {}: the VRAM trim's tier {} (KELVAROQ_CARD_EVACUATE)",
            if held {
                "held, the card has room"
            } else {
                "goes on, the card is pressed"
            },
            tier.name()
        );
    }
    allowed
}

static EVACUATE_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static EVACUATED: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

static EVACUATE_HOLDS: AtomicU64 = AtomicU64::new(0);

static EVACUATED_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);

fn evacuate_due() -> bool {
    evacuate_on()
        && crate::textures::heap::tracked()
        && evacuate_now()
        && (evacuation::resume_due(crate::submission::frame::current())
            || EVACUATED_AT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1)))
}

fn evacuate(m: &mut Mips) {
    if !evacuate_on() || !crate::textures::heap::tracked() || !evacuate_now() {
        return;
    }
    {
        let resumed = evacuation::resume_due(crate::submission::frame::current());
        let mut at = EVACUATED_AT.lock().unwrap_or_else(|e| e.into_inner());
        if !resumed && at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(1)) {
            return;
        }
        *at = Some(std::time::Instant::now());
    }
    evacuation::run(m);
}

pub(crate) fn copy_refused(handle: u64, new: &Arc<Hosted>, old: &Arc<Hosted>) {
    EVACUATED[6].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    with_mips(|m| {
        let Mips { slots, store, .. } = m;
        let Ok(r) = record_in(slots, handle) else { return };
        let Some((first, shape, shown)) = r.shown.clone() else { return };
        if !Arc::ptr_eq(&shown, new) {
            return;
        }
        if let Some(name) = r.shown_name {
            store.release(name, new);
            r.shown_name = store.enter(name, r.key, old).then_some(name);
        }
        r.shown = Some((first, shape, old.clone()));
    });
    say_evacuated();
}

fn say_evacuated() {
    static SAID: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(10)) {
            return;
        }
        *said = Some(std::time::Instant::now());
    }
    let c = EVACUATED.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed));
    let [all, taken] = crate::textures::heap::bytes().unwrap_or_default();
    let [heaps, ..] = crate::textures::heap::blocks().unwrap_or_default();
    tracing::info!(
        "mip handles: sparse heaps evacuated since the last line: {} passes, {} textures moved ({} MB copied on the \
         card), {} kept textures dropped, {} moves given up, {} moves undone (copy not recorded, the old texture \
         kept); the streamed heaps at most {} MB during a pass, now {} heaps, {} MB, {} MB of it taken",
        c[0],
        c[1],
        c[2] >> 20,
        c[3],
        c[4],
        c[6],
        c[5] >> 20,
        heaps,
        all >> 20,
        taken >> 20
    );
    evacuation::say_aside();
    apart::line();
}

#[derive(Clone, Copy, Debug)]
pub struct Loaded {
    pub texture: usize,
    pub desc: [u32; 14],
    pub memory: usize,
    pub size: u64,
}

struct Loading {
    field: bool,
    told: bool,
    objects: u32,
    unsent: Option<Unsent>,
    sent: bool,
}

struct Unsent {
    _buffer: ID3D12Resource,
    base: *const u8,
    copies: Vec<UploadCopy>,
}
unsafe impl Send for Unsent {}
unsafe impl Sync for Unsent {}

thread_local! {
    static NOTES: std::cell::RefCell<Vec<(u64, usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn hand_out_loaded(l: &Loaded) -> u64 {
    let _zone = kelvaroq_tracy::zone!("mips: a loaded texture handed out");
    add(LOADED_HANDED, 1);
    let key = crate::textures::resource::placed_desc_key(&l.desc);
    let shape = crate::textures::events::handle_shape(&key, 0);
    let hosted = shape.as_deref().and_then(Hosted::for_loaded);
    let texture = l.texture;
    let range = Range {
        kind: Kind::Whole,
        texinfo: l.texture,
        class: 0,
        desc: l.desc,
        first: 0,
        size: l.size,
        cpu_read: false,
        shifted: false,
        content: None,
    };
    let mut record = Record {
        range,
        key,
        shown: None,
        shown_name: None,
        shown_whole: false,
        target: 0,
        changes: VecDeque::new(),
        next_change: 0,
        cpu_slices: BTreeMap::new(),
        cpu_image: None,
        loaded: Some(Box::new(Loading { field: false, told: false, objects: 0, unsent: None, sent: false })),
    };
    let mut ops = Vec::new();
    match (&shape, &hosted) {
        (Some(shape), Some(hosted)) if l.memory != 0 && l.size != 0 => {
            let bytes = unsafe { std::slice::from_raw_parts(l.memory as *const u8, l.size as usize) };
            let mips = shape.layout().desc.mips;
            let d = detile(shape, hosted, (0, mips), 0, bytes, Source::Loaded, None);
            let layout = shape.layout();
            let expected: u32 = (0..mips).map(|level| volume::groups(layout, level)).sum();
            let missing = (expected as usize).saturating_sub(d.done.len());
            if d.misplaced || missing > 0 {
                premise(PLACE, || {
                    format!(
                        "loaded texture {texture:#x}: {missing} of its (level, slice) pieces are not in its {:#x} bytes \
                         where the layout puts them (size {:#x}): not uploaded",
                        l.size, layout.size
                    )
                });
            }
            if let Some(Op::Upload { buffer, copies, .. }) = &d.upload
                && let Some(loading) = record.loaded.as_mut()
            {
                loading.unsent = Some(Unsent { _buffer: buffer.clone(), base: d.base, copies: copies.clone() });
            }
            ops.extend(d.upload);
            ops.push(Op::Shows { handle: 0, change: None, hosted: hosted.clone() });
            record.shown = Some((0, shape.clone(), hosted.clone()));
        }
        _ => premise(PLACE, || {
            format!(
                "the layout library knows no console layout of loaded texture {texture:#x}'s description, or it has \
                 no bytes: it is not uploaded"
            )
        }),
    }
    let handle = with_mips(|m| {
        let handle = insert(m, record);
        if handle == HANDLE {
            return handle;
        }
        if let (Some(shape), Some(hosted)) = (&shape, &hosted)
            && let Some(Op::Shows { handle: h, .. }) = ops.last_mut()
        {
            *h = handle;
            ahead(hosted);
            let mut queued = OPS.lock().unwrap_or_else(|e| e.into_inner());
            crate::textures::events::handle_shows(handle, key, 0, shape.clone(), hosted.clone());
            queued.extend(ops);
        }
        handle
    });
    if handle != HANDLE {
        NOTES.with(|n| n.borrow_mut().push((handle, l.memory, l.size as usize)));
    }
    handle
}

fn shape_first() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_MIP_SHAPE_FIRST").map_or(true, |v| v.trim() != "0");
        tracing::info!(
            on,
            "mip handles: a texture's release whose memory is no handle {} (KELVAROQ_MIP_SHAPE_FIRST)",
            if on { "takes no lock" } else { "takes the handles' lock" }
        );
        on
    })
}

fn no_record(value: u64) -> bool {
    parts(value).is_none_or(|(_, generation)| generation == 0) && shape_first()
}

pub fn is_loaded(handle: u64) -> bool {
    if no_record(handle) {
        return false;
    }
    with_mips_read(|m| record_ref(m, handle).is_ok_and(|r| r.loaded.is_some()))
}

pub fn field_names(handle: u64, names: bool) {
    if no_record(handle) {
        return;
    }
    with_mips(|m| {
        let Ok(r) = record(m, handle) else { return };
        let Some(l) = r.loaded.as_mut() else { return };
        let first = !l.told;
        l.told = true;
        l.field = names;
        if l.field || l.objects > 0 {
            return;
        }
        if first {
            add(UNNAMED, 1);
        }
        add(LOADED_RELEASED, 1);
        free(m, handle);
    });
}

pub(crate) enum AtHandle {
    Mip,
    Loaded(ID3D12Resource, u32),
    Refused,
}

pub(crate) fn object_asked(handle: u64, words: &[u32; 14], layout: u32) -> AtHandle {
    let hosted = with_mips(|m| {
        let r = match record(m, handle) {
            Ok(r) => r,
            Err(kind) => {
                add(OBJECTS_ASKED, 1);
                premise(kind, || format!("a resource object asked for at {handle:#x}"));
                return Err(AtHandle::Mip);
            }
        };
        if r.loaded.is_none() {
            add(OBJECTS_ASKED, 1);
            return Err(AtHandle::Mip);
        }
        let texinfo = r.range.texinfo;
        let mut asked = crate::textures::resource::placed_desc_key(words);
        if asked[11] == 0 {
            asked[11] = r.key[11];
        }
        if asked != r.key {
            premise(OTHER_DESC, || {
                format!(
                    "a resource object asked for at loaded handle {handle:#x} (texture {texinfo:#x}) with description \
                     {words:x?}, not the handle's {:x?}: refused",
                    r.key
                )
            });
            return Err(AtHandle::Refused);
        }
        const WRITES: [u32; 9] = [2, 3, 4, 8, 10, 20, 23, 26, 29];
        if WRITES.contains(&layout) {
            premise(LAYOUT, || {
                format!(
                    "a resource object asked for at loaded handle {handle:#x} (texture {texinfo:#x}) in layout {layout}, \
                     which writes"
                )
            });
        }
        let Some((_, _, hosted)) = r.shown.clone() else {
            premise(PLACE, || format!("a resource object asked for at loaded handle {handle:#x}, which has no texture: refused"));
            return Err(AtHandle::Refused);
        };
        if let Some(l) = r.loaded.as_mut() {
            l.objects += 1;
        }
        Ok(hosted)
    });
    let hosted = match hosted {
        Ok(hosted) => hosted,
        Err(answer) => return answer,
    };
    match hosted.texture(crate::textures::events::Maker::Slot) {
        Some(texture) => {
            add(OBJECTS_MADE, 1);
            AtHandle::Loaded(texture.clone(), hosted.rest().0 as u32)
        }
        None => {
            premise(PLACE, || format!("a resource object asked for at loaded handle {handle:#x}, whose texture the host did not make: refused"));
            object_gone(handle);
            AtHandle::Refused
        }
    }
}

pub(crate) fn object_gone(handle: u64) {
    with_mips(|m| {
        let Ok(r) = record(m, handle) else { return };
        let Some(l) = r.loaded.as_mut() else { return };
        l.objects = l.objects.saturating_sub(1);
        if !l.told || l.field || l.objects > 0 {
            return;
        }
        add(LOADED_RELEASED, 1);
        free(m, handle);
    });
}

pub(crate) fn object_mapped(handle: u64) {
    premise(MAPPED, || format!("the resource object at loaded handle {handle:#x} was mapped: given the handle"));
}

pub(crate) fn arena_texture(address: u64, view: bool, desc: &[u32; 14]) {
    if crate::memory::finals::in_class(crate::memory::finals::Class::Streamed, address as usize) {
        in_chunk(address, view, desc);
        return;
    }
    ARENA_NOTES.with(|n| {
        let mut n = n.borrow_mut();
        if n.len() == ARENA_NOTED {
            n.pop_front();
        }
        n.push_back((address, view, *desc));
    });
}

pub(crate) fn placed_arena_textures(chunks: &[(usize, usize)]) {
    let notes = ARENA_NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()));
    for (address, view, desc) in notes {
        let at = address as usize;
        if chunks.iter().any(|&(c, n)| at >= c && at - c < n) {
            in_chunk(address, view, &desc);
        }
    }
}

fn in_chunk(address: u64, view: bool, desc: &[u32; 14]) {
    let kind = if view { "view" } else { "object" };
    premise(ARENA, || format!("a texture {kind} at {address:#x}, in a resource's chunk, of description {desc:x?}"));
    let mut seen = ARENA_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < ARENA_SAID && seen.insert((view, *desc)) {
        tracing::debug!(
            "mip handles: a texture {kind} in a resource's chunk of a description not seen there before \
             (number {} of at most {ARENA_SAID} said): at {address:#x}, description {desc:x?}",
            seen.len()
        );
    }
}

const ARENA_SAID: usize = 64;
static ARENA_SEEN: Mutex<BTreeSet<(bool, [u32; 14])>> = Mutex::new(BTreeSet::new());

const ARENA_NOTED: usize = 256;

thread_local! {
    static ARENA_NOTES: std::cell::RefCell<VecDeque<(u64, bool, [u32; 14])>> =
        const { std::cell::RefCell::new(VecDeque::new()) };
}

pub(crate) fn sent(handle: u64) {
    with_mips(|m| {
        if let Ok(r) = record(m, handle)
            && let Some(l) = r.loaded.as_mut()
        {
            l.unsent = None;
            l.sent = true;
        }
    });
}

pub fn level_image(handle: u64, level: u32) -> Option<CpuImage> {
    let _zone = kelvaroq_tracy::zone!("mips: a loaded level's image");
    enum Got {
        Image(CpuImage),
        Card(Arc<Hosted>, Plan),
    }
    let got = with_mips_read(|m| {
        let r = match record_ref(m, handle) {
            Ok(r) => r,
            Err(kind) => {
                premise(kind, || format!("level_image({handle:#x}, {level})"));
                return None;
            }
        };
        let texinfo = r.range.texinfo;
        let Some(l) = r.loaded.as_ref() else {
            premise(OTHER_KIND, || format!("level_image({handle:#x}, {level}) of a mip handle"));
            return None;
        };
        if l.objects > 0 {
            premise(READ_OBJECT, || {
                format!("level {level} of loaded texture {texinfo:#x} (handle {handle:#x}) asked for: it has a resource object")
            });
            return None;
        }
        let Some((_, shape, hosted)) = r.shown.clone() else {
            premise(NOT_READ, || format!("level {level} of loaded handle {handle:#x} asked for: it has no texture"));
            return None;
        };
        let Some(plan) = plan(&shape, &hosted, level) else {
            premise(NOT_READ, || format!("level {level} of loaded handle {handle:#x} asked for: it does not hold it"));
            return None;
        };
        match &l.unsent {
            Some(u) => {
                let mut at = Vec::with_capacity(plan.parts.len());
                for &(sub, _) in &plan.parts {
                    let Some(copy) = u.copies.iter().find(|c| c.subresource == sub) else {
                        premise(NOT_READ, || {
                            format!("level {level} of loaded handle {handle:#x} asked for: subresource {sub} was not detiled")
                        });
                        return None;
                    };
                    at.push((sub, copy.footprint));
                }
                let bytes = unsafe { tight(u.base, &at, plan.rows, plan.row_bytes) };
                add(IMAGES_UPLOAD, 1);
                Some(Got::Image(plan.image(bytes)))
            }
            None if l.sent => Some(Got::Card(hosted, plan)),
            None => {
                premise(NOT_READ, || format!("level {level} of loaded handle {handle:#x} asked for: it had no upload memory"));
                None
            }
        }
    })?;
    let (hosted, plan) = match got {
        Got::Image(image) => return Some(image),
        Got::Card(hosted, plan) => (hosted, plan),
    };
    let began = std::time::Instant::now();
    let read = crate::host::host()
        .zip(hosted.made())
        .and_then(|(host, texture)| host.read_now(texture, &plan.parts, plan.total));
    add(WAIT_US, began.elapsed().as_micros() as u64);
    let Some(bytes) = read else {
        premise(NOT_READ, || format!("level {level} of loaded handle {handle:#x} could not be read back from the card"));
        return None;
    };
    add(IMAGES_CARD, 1);
    let bytes = unsafe { tight(bytes.as_ptr(), &plan.parts, plan.rows, plan.row_bytes) };
    Some(plan.image(bytes))
}

pub fn memory_start(handle: u64, len: usize) -> Option<Vec<u8>> {
    let _zone = kelvaroq_tracy::zone!("mips: a loaded texture's memory rebuilt");
    let layout = with_mips_read(|m| match record_ref(m, handle) {
        Ok(r) if r.loaded.is_some() => r.shown.as_ref().map(|(_, shape, _)| shape.layout().clone()),
        _ => None,
    });
    let Some(layout) = layout else {
        premise(NOT_READ, || format!("the memory of loaded handle {handle:#x} asked for: it has no texture"));
        return None;
    };
    let len = len.min(layout.size as usize);
    let three_d = layout.desc.dimension == kelvaroq_formats::texture::Dimension::Tex3d;
    let slices = if three_d { 1 } else { layout.slices };
    let mut tiled = vec![0u8; layout.size as usize];
    for level in 0..layout.desc.mips.min(layout.mips.len() as u32) {
        let mut image = None;
        for slice in 0..slices {
            if volume::span(&layout, level, slice).0 >= len as u64 {
                continue;
            }
            if image.is_none() {
                image = Some(level_image(handle, level)?);
            }
            let i = image.as_ref()?;
            let slice_bytes = i.row_bytes as usize * i.rows as usize;
            let rows = if three_d { i.bytes.get(..) } else { i.bytes.get(slice as usize * slice_bytes..) };
            let put = rows.map(|rows| layout.tile(&mut tiled, level, slice, rows, i.row_bytes as usize, slice_bytes));
            if !matches!(put, Some(Ok(()))) {
                premise(NOT_READ, || {
                    format!("the memory of loaded handle {handle:#x} asked for: level {level} of slice {slice} is not put back by its layout ({put:?})")
                });
                return None;
            }
        }
    }
    tiled.truncate(len);
    Some(tiled)
}

struct Plan {
    parts: Vec<(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
    total: u64,
    rows: u32,
    row_bytes: u32,
    width: u32,
    height: u32,
    depth: u32,
}

impl Plan {
    fn image(&self, bytes: Vec<u8>) -> CpuImage {
        CpuImage {
            bytes: bytes.into(),
            width: self.width,
            height: self.height,
            depth: self.depth,
            row_bytes: self.row_bytes,
            rows: self.rows,
        }
    }
}

fn plan(shape: &Shape, hosted: &Hosted, level: u32) -> Option<Plan> {
    let host = crate::host::host()?;
    let d = hosted.desc();
    let three_d = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let slices = if three_d { 1 } else { u32::from(d.DepthOrArraySize).max(1) };
    let (base, _) = shape.levels();
    let mut parts = Vec::with_capacity(slices as usize);
    let (mut total, mut rows, mut row_bytes) = (0u64, 0u32, 0u64);
    for slice in 0..slices {
        let sub = subresource(shape, hosted, level, slice)?;
        let mut f = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut bytes = 0u64;
        total = total.next_multiple_of(PLACEMENT);
        unsafe {
            host.device.GetCopyableFootprints(d, sub, 1, total, Some(&mut f), Some(&mut rows), Some(&mut row_bytes), Some(&mut bytes));
        }
        if bytes == u64::MAX || bytes == 0 {
            return None;
        }
        total += bytes;
        parts.push((sub, f));
    }
    let host_level = level.checked_sub(base)?;
    let depth = if three_d { (u32::from(d.DepthOrArraySize) >> host_level).max(1) } else { slices };
    Some(Plan {
        parts,
        total,
        rows,
        row_bytes: u32::try_from(row_bytes).ok()?,
        width: u32::try_from((d.Width >> host_level).max(1)).ok()?,
        height: (d.Height >> host_level).max(1),
        depth,
    })
}

unsafe fn tight(base: *const u8, parts: &[(u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)], rows: u32, row_bytes: u32) -> Vec<u8> {
    let (rows, row_bytes) = (rows as usize, row_bytes as usize);
    let mut out = Vec::with_capacity(parts.iter().map(|(_, f)| f.Footprint.Depth as usize * rows * row_bytes).sum());
    for (_, f) in parts {
        let pitch = f.Footprint.RowPitch as usize;
        for row in 0..f.Footprint.Depth as usize * rows {
            let from = unsafe { std::slice::from_raw_parts(base.add(f.Offset as usize + row * pitch), row_bytes) };
            out.extend_from_slice(from);
        }
    }
    out
}

pub(crate) fn placed_pages(chunks: &[(usize, usize)]) -> Vec<(usize, usize)> {
    const SMALL: usize = 4096;
    let notes = NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()));
    if notes.is_empty() {
        return Vec::new();
    }
    let live: Vec<bool> =
        with_mips_read(|m| notes.iter().map(|&(h, ..)| record_ref(m, h).is_ok_and(|r| r.loaded.is_some())).collect());
    let mut ranges = Vec::with_capacity(notes.len());
    for (&(_, at, len), live) in notes.iter().zip(live) {
        if !crate::memory::pager::in_arena(at, len.max(1)) {
            add(OUTSIDE_ARENA, 1);
            add(OUTSIDE_BYTES, len as u64);
            continue;
        }
        if !live || !chunks.iter().any(|&(c, n)| at >= c && at + len <= c + n) {
            add(NOTES_UNUSED, 1);
            continue;
        }
        ranges.push((at, at + len));
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let noted: usize = merged.iter().map(|&(a, b)| b - a).sum();
    let pages: Vec<(usize, usize)> = merged
        .into_iter()
        .filter_map(|(a, b)| {
            let (a, b) = (a.next_multiple_of(SMALL), b / SMALL * SMALL);
            (a < b).then_some((a, b))
        })
        .collect();
    let given: usize = pages.iter().map(|&(a, b)| b - a).sum();
    add(SHARED_BYTES, (noted - given) as u64);
    pages
}

static GIVEN_UP: AtomicU64 = AtomicU64::new(0);

pub(crate) fn given_up(discarded: u64, reset: u64, refused: u64) {
    GIVEN_UP.fetch_add(discarded + reset, Relaxed);
    add(DISCARDED_BYTES, discarded);
    add(RESET_BYTES, reset);
    if refused > 0 {
        premise(NOT_GIVEN, || format!("{refused:#x} bytes of loaded textures' pages the system would not take back"));
    }
}

pub(crate) fn given_up_bytes() -> u64 {
    GIVEN_UP.load(Relaxed)
}

const UNKNOWN: usize = 0;
const STALE: usize = 1;
const OTHER_DESC: usize = 2;
const OUTSIDE: usize = 3;
const UNLANDED: usize = 4;
const PLACE: usize = 5;
const NO_CHANGE: usize = 6;
const OTHER_KIND: usize = 7;
const LAYOUT: usize = 8;
const MAPPED: usize = 9;
const ARENA: usize = 10;
const READ_OBJECT: usize = 11;
const NOT_READ: usize = 12;
const NOT_GIVEN: usize = 13;
const KEPT_UNNAMED: usize = 14;
const KEPT_OTHER_DESC: usize = 15;
const KEPT_READ: usize = 16;
const KEPT_NO_BUDGET: usize = 17;
const PREMISES: usize = 18;
const PREMISE_NAMES: [&str; PREMISES] = [
    "a handle not known",
    "a handle used after its release",
    "a view or an object of another description than the handle's",
    "bytes landing past a transient buffer, at a handle, or twice in a buffer",
    "a buffer never completed (a view of levels whose reads have not landed, a release with reads to land, a failed read)",
    "a level's place in the layout disagreeing with a read's or a loaded texture's bytes or size",
    "a read or an issue with no change open",
    "a handle of one kind used as the other (a mip handle's call with a loaded handle, or the reverse)",
    "a resource object at a loaded handle asked for in a layout that writes",
    "a loaded handle's resource object mapped",
    "a texture view or object in a resource's chunk of the streaming arena (must be none: loaded textures are at their handles)",
    "a CPU reader's loaded texture with a resource object (its state is the title's lists')",
    "a loaded texture's level not read back",
    "loaded textures' pages the system would not take back",
    "a mip texture with no name (no file record for its texinfo, or the texinfo before its file's table): never kept",
    "a name found in the store with another description than the change's (the name does not name one texture)",
    "a read made for a change answered from the store",
    "no budget reported for the card's memory (nothing is kept)",
];
static WRONG: [AtomicU64; PREMISES] = [const { AtomicU64::new(0) }; PREMISES];

fn premise(kind: usize, what: impl FnOnce() -> String) {
    if WRONG[kind].fetch_add(1, Relaxed) == 0 {
        tracing::warn!(
            "mip handles: a premise is wrong: {}: {} (said once; counted in the line \"mip handles: premises\")",
            PREMISE_NAMES[kind],
            what()
        );
    }
}

const HANDED_WHOLE: usize = 0;
const HANDED_IN_PLACE: usize = 1;
const GROWN: usize = 2;
const SHRUNK: usize = 3;
const RELEASED: usize = 4;
const READS: usize = 5;
const READ_BYTES: usize = 6;
const DETILED_BYTES: usize = 7;
const CARD_COPIES: usize = 8;
const CARD_BYTES: usize = 9;
const VIEWS: usize = 10;
const VIEWS_DEVICE: usize = 11;
const EXCHANGED: usize = 12;
const SLOTS_REMADE: usize = 13;
const OBJECTS_ASKED: usize = 14;
const NO_UPLOAD: usize = 15;
const NOT_DETILED: usize = 16;
const LOADED_HANDED: usize = 17;
const LOADED_RELEASED: usize = 18;
const LOADED_BYTES: usize = 19;
const UNNAMED: usize = 20;
const OBJECTS_MADE: usize = 21;
const IMAGES_UPLOAD: usize = 22;
const IMAGES_CARD: usize = 23;
const WAIT_US: usize = 24;
const DISCARDED_BYTES: usize = 25;
const RESET_BYTES: usize = 26;
const SHARED_BYTES: usize = 27;
const OUTSIDE_ARENA: usize = 28;
const OUTSIDE_BYTES: usize = 29;
const NOTES_UNUSED: usize = 30;
const FROM_SHOWN: usize = 31;
const FROM_KEPT: usize = 32;
const NOT_FOUND: usize = 33;
const READS_SAVED: usize = 34;
const READ_BYTES_SAVED: usize = 35;
const KEPT_ENTERED: usize = 36;
const DROPPED: usize = 37;
const DROPPED_BYTES: usize = 38;
const SUPERSEDED: usize = 39;
const NOT_INDEXED: usize = 40;
const COUNTS: usize = 41;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

#[inline]
fn add(i: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    FRAME[i].fetch_add(n, Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (i, n, &FRAME);
}

pub(crate) fn remade(n: u64) {
    add(SLOTS_REMADE, n);
}

pub(crate) fn line(frames: f64) {
    late::report();
    returns::report();
    #[cfg(feature = "diagnostics")]
    {
        let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64 / frames);
        let mb = |i: usize| c[i] / 1e6;
        if c.iter().any(|&n| n > 0.0) {
            let (live, buffers) = with_mips_read(|m| (m.slots.iter().filter(|s| s.record.is_some()).count(), m.buffers.len()));
            tracing::debug!(
                "mip handles per frame: handed out {:.2} whole, {:.2} in place; level sets grown {:.2}, shrunk {:.2}; \
                 released {:.2}; reads into transient buffers {:.2}, {:.2} MB; detiled {:.2} MB (reads with no upload \
                 memory {:.2}, slices not detiled {:.2}); card copies {:.1} subresources, {:.2} MB; views of handles \
                 {:.1}, through device 0x230 {:.2}; textures exchanged {:.2}, slots made again {:.1}; resource \
                 objects asked for at a handle {:.2}; now {live} handles, {buffers} buffers waiting for bytes",
                c[HANDED_WHOLE],
                c[HANDED_IN_PLACE],
                c[GROWN],
                c[SHRUNK],
                c[RELEASED],
                c[READS],
                mb(READ_BYTES),
                mb(DETILED_BYTES),
                c[NO_UPLOAD],
                c[NOT_DETILED],
                c[CARD_COPIES],
                mb(CARD_BYTES),
                c[VIEWS],
                c[VIEWS_DEVICE],
                c[EXCHANGED],
                c[SLOTS_REMADE],
                c[OBJECTS_ASKED],
            );
            let images = c[IMAGES_CARD].max(f64::MIN_POSITIVE);
            tracing::debug!(
                "loaded handles per frame: handed out {:.2}, released {:.2} ({:.2} named by nothing when made); detiled at the place {:.2} MB; resource objects made at a handle {:.2}; level images from upload memory {:.2}, read back from the card {:.2} (waited {:.3} ms each); pages given up {:.3} MB (discarded {:.3}, reset {:.3}); texture bytes on shared pages {:.3} MB; textures outside the arena {:.2} ({:.3} MB); noted textures not taken (released, or outside the place's chunks) {:.2}",
                c[LOADED_HANDED],
                c[LOADED_RELEASED],
                c[UNNAMED],
                mb(LOADED_BYTES),
                c[OBJECTS_MADE],
                c[IMAGES_UPLOAD],
                c[IMAGES_CARD],
                c[WAIT_US] / 1e3 / images,
                mb(DISCARDED_BYTES) + mb(RESET_BYTES),
                mb(DISCARDED_BYTES),
                mb(RESET_BYTES),
                mb(SHARED_BYTES),
                c[OUTSIDE_ARENA],
                mb(OUTSIDE_BYTES),
                c[NOTES_UNUSED],
            );
        }
        let (kept, kept_bytes, stored) = with_mips_read(|m| (m.store.kept.len(), m.store.kept_bytes, m.store.by_name.len()));
        let found = [FROM_SHOWN, FROM_KEPT, NOT_FOUND, KEPT_ENTERED, DROPPED];
        if kept > 0 || found.iter().any(|&i| c[i] > 0.0) {
            let card = crate::memory::card_budget::figures().map_or("not reported".to_owned(), |f| {
                let heaps = crate::textures::heap::bytes().map_or(String::new(), |[heaps, taken]| {
                    format!(
                        "; the host textures' heaps: {} MB, {} MB of them free ({} MB asked free by the budget now)",
                        heaps >> 20,
                        heaps.saturating_sub(taken) >> 20,
                        (f.used + f.reserve()).saturating_sub(f.target()) >> 20
                    )
                });
                format!(
                    "{} MB in use against a target of {} MB (a budget of {} MB, the reserve {} MB){heaps}",
                    f.used >> 20,
                    f.target() >> 20,
                    f.budget >> 20,
                    f.reserve() >> 20
                )
            });
            tracing::debug!(
                "kept mip textures per frame: changes answered from a shown texture {:.2}, from a kept one {:.2}, not \
                 found {:.2}; reads not made {:.2}, {:.2} MB; textures kept {:.2}, dropped for the limit {:.2} ({:.2} \
                 MB), kept ones replaced by a new texture of their name {:.2}, new textures of a name shown elsewhere \
                 (not indexed) {:.2}; now {kept} kept textures, {:.1} MB, {} shown; the card: {card}",
                c[FROM_SHOWN],
                c[FROM_KEPT],
                c[NOT_FOUND],
                c[READS_SAVED],
                mb(READ_BYTES_SAVED),
                c[KEPT_ENTERED],
                c[DROPPED],
                mb(DROPPED_BYTES),
                c[SUPERSEDED],
                c[NOT_INDEXED],
                kept_bytes as f64 / 1e6,
                stored - kept,
            );
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = frames;
    static SAID: AtomicU64 = AtomicU64::new(0);
    let wrong: [u64; PREMISES] = std::array::from_fn(|i| WRONG[i].load(Relaxed));
    let sum: u64 = wrong.iter().sum();
    if sum != SAID.swap(sum, Relaxed) {
        let all: Vec<String> =
            wrong.iter().zip(PREMISE_NAMES).filter(|(n, _)| **n > 0).map(|(n, name)| format!("{name} {n}")).collect();
        tracing::warn!("mip handles: premises found wrong since the start (each said once): {}", all.join("; "));
    }
}
