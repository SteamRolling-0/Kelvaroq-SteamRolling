// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Mutex, RwLock};
#[cfg(feature = "diagnostics")]
use std::sync::Weak;

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::{Host, HostList};
use crate::memory::shadow::Shadow;

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

pub(crate) struct Readback {
    pub(crate) start: usize,
    pub(crate) len: usize,
    #[cfg(feature = "diagnostics")]
    coherent: bool,
    alive: AtomicBool,
    #[cfg(feature = "diagnostics")]
    copy: Mutex<Weak<Shadow>>,
    buffers: Mutex<Vec<(ID3D12Resource, u64)>>,
    in_air: Mutex<VecDeque<u64>>,
    landed_sent: AtomicU64,
    sent: AtomicU64,
    seq: AtomicU64,
    hash: Mutex<Option<[u8; 32]>>,
    #[cfg(feature = "diagnostics")]
    landings: AtomicU64,
    #[cfg(feature = "diagnostics")]
    reads: [AtomicU64; FOUND],
    #[cfg(feature = "diagnostics")]
    cpu_writes: AtomicU64,
    #[cfg(feature = "diagnostics")]
    verify: Mutex<Option<([u8; 32], u64, u64)>>,
    #[cfg(feature = "diagnostics")]
    verified: AtomicU64,
    #[cfg(feature = "diagnostics")]
    checked: AtomicU64,
    #[cfg(feature = "diagnostics")]
    said: AtomicBool,
}

#[cfg(feature = "diagnostics")]
const FOUND: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
enum Judged {
    Not,
    Same([u8; 32], u64),
    Differs([u8; 32], u64, bool),
}

impl Readback {
    fn new(start: usize, len: usize, coherent: bool) -> Self {
        #[cfg(not(feature = "diagnostics"))]
        let _ = coherent;
        Readback {
            start,
            len,
            #[cfg(feature = "diagnostics")]
            coherent,
            alive: AtomicBool::new(true),
            #[cfg(feature = "diagnostics")]
            copy: Mutex::new(Weak::new()),
            buffers: Mutex::default(),
            in_air: Mutex::default(),
            landed_sent: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            seq: AtomicU64::new(0),
            hash: Mutex::new(None),
            #[cfg(feature = "diagnostics")]
            landings: AtomicU64::new(0),
            #[cfg(feature = "diagnostics")]
            reads: [const { AtomicU64::new(0) }; FOUND],
            #[cfg(feature = "diagnostics")]
            cpu_writes: AtomicU64::new(0),
            #[cfg(feature = "diagnostics")]
            verify: Mutex::new(None),
            #[cfg(feature = "diagnostics")]
            verified: AtomicU64::new(0),
            #[cfg(feature = "diagnostics")]
            checked: AtomicU64::new(0),
            #[cfg(feature = "diagnostics")]
            said: AtomicBool::new(false),
        }
    }

    fn landing_begins(&self, ordered: bool) {
        self.seq.fetch_add(1, Relaxed);
        if ordered {
            std::sync::atomic::fence(Release);
        }
    }

    fn landing_ends(&self, hash: Option<[u8; 32]>, ordered: bool) {
        self.left(hash, 1, ordered);
    }

    fn uploaded(&self, hash: [u8; 32], ordered: bool) {
        self.left(Some(hash), 2, ordered);
    }

    fn left(&self, hash: Option<[u8; 32]>, step: u64, ordered: bool) {
        let mut left = self.hash.lock().unwrap_or_else(|e| e.into_inner());
        *left = hash;
        if ordered {
            self.seq.fetch_add(step, Release);
        } else {
            drop(left);
            self.seq.fetch_add(step, Relaxed);
        }
    }

    fn judge(&self, sample: impl FnOnce() -> Option<[u8; 32]>, before_lock: impl FnOnce(), ordered: bool) -> Judged {
        let seq = self.seq.load(if ordered { Acquire } else { Relaxed });
        if seq % 2 != 0 {
            return Judged::Not;
        }
        let Some(now) = sample() else {
            return Judged::Not;
        };
        let left = if ordered {
            std::sync::atomic::fence(Acquire);
            before_lock();
            let left = self.hash.lock().unwrap_or_else(|e| e.into_inner());
            if self.seq.load(Relaxed) != seq {
                return Judged::Not;
            }
            *left
        } else {
            if self.seq.load(Relaxed) != seq {
                return Judged::Not;
            }
            before_lock();
            *self.hash.lock().unwrap_or_else(|e| e.into_inner())
        };
        match left {
            Some(left) if left == now => Judged::Same(now, seq),
            left => Judged::Differs(now, seq, left.is_some()),
        }
    }

    pub(crate) fn copy_made(&self, shadow: &Arc<Shadow>) {
        #[cfg(feature = "diagnostics")]
        {
            *self.copy.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(shadow);
        }
        #[cfg(not(feature = "diagnostics"))]
        let _ = shadow;
    }

    fn buffer(&self, host: &Host, number: u64) -> Option<ID3D12Resource> {
        const MOST: usize = 4;
        let finished = crate::host::finished();
        let mut buffers = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(b) = buffers.iter_mut().find(|(_, used)| *used <= finished) {
            b.1 = number;
            return Some(b.0.clone());
        }
        let buffer = host.read_back_buffer(crate::memory::host_pools::Pool::ReadBack, self.len as u64)?;
        crate::host::name(&buffer, || format!("readback object {:#x}+{:#x}, copied back", self.start, self.len));
        add(BUFFERS, 1);
        add(BUFFER_BYTES, self.len as u64);
        if buffers.len() < MOST {
            buffers.push((buffer.clone(), number));
        }
        Some(buffer)
    }
}

static OBJECTS: RwLock<BTreeMap<usize, Arc<Readback>>> = RwLock::new(BTreeMap::new());
static ANY: AtomicBool = AtomicBool::new(false);

fn seqlock() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_READBACK_SEQLOCK").ok().is_none_or(|v| v.trim() != "0"))
}

pub(crate) fn apart() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_READBACK_RANGES").ok().is_none_or(|v| v.trim() != "0"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ranges(Vec<(usize, usize)>);

impl Ranges {
    pub(crate) fn add(&mut self, from: usize, to: usize, apart: bool) {
        if from >= to {
            return;
        }
        if !apart {
            match self.0.first_mut() {
                Some(r) => *r = (r.0.min(from), r.1.max(to)),
                None => self.0.push((from, to)),
            }
            self.0.truncate(1);
            return;
        }
        let first = self.0.partition_point(|r| r.1 < from);
        let mut last = first;
        let (mut a, mut b) = (from, to);
        while let Some(&(s, e)) = self.0.get(last)
            && s <= to
        {
            a = a.min(s);
            b = b.max(e);
            last += 1;
        }
        self.0.splice(first..last, [(a, b)]);
    }

    pub(crate) fn as_slice(&self) -> &[(usize, usize)] {
        &self.0
    }

    pub(crate) fn span(&self) -> Option<(usize, usize)> {
        Some((self.0.first()?.0, self.0.last()?.1))
    }

    pub(crate) fn bytes(&self) -> usize {
        self.0.iter().map(|r| r.1 - r.0).sum()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn object_ranges<'a>(start: usize, len: usize, written: impl IntoIterator<Item = &'a Ranges>, apart: bool) -> Ranges {
    let mut out = Ranges::default();
    let end = start + len;
    for ranges in written {
        for &(a, b) in ranges.as_slice() {
            let (from, to) = (a.max(start) - start, b.min(end).saturating_sub(start));
            out.add(from, to, apart);
        }
    }
    out
}

fn objects() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, Arc<Readback>>> {
    OBJECTS.read().unwrap_or_else(|e| e.into_inner())
}

fn objects_mut() -> std::sync::RwLockWriteGuard<'static, BTreeMap<usize, Arc<Readback>>> {
    OBJECTS.write().unwrap_or_else(|e| e.into_inner())
}

const MADE: usize = 0;
const MADE_BYTES: usize = 2;
const RELEASED: usize = 4;
const OVER: usize = 5;
const WRITER_SUBMISSIONS: usize = 6;
const COPIES: usize = 7;
const COPY_BYTES: usize = 8;
const NO_BUFFER: usize = 9;
const NO_LIST: usize = 10;
const BUFFERS: usize = 11;
const BUFFER_BYTES: usize = 12;
const LANDED: usize = 13;
const LANDED_BYTES: usize = 14;
const LATENCY_FRAMES: usize = 15;
const LATENCY_MOST: usize = 16;
const GONE: usize = 17;
const NOT_MAPPED: usize = 18;
const READ_CURRENT: usize = 19;
const READ_IN_AIR: usize = 20;
const READ_NOTHING: usize = 23;
const READ_NEVER: usize = 24;
const WRITE_LOCKS: usize = 25;
const CLOSES: usize = 26;
const CLOSE_UNCHANGED: usize = 27;
const CPU_WRITES: usize = 28;
const CPU_WRITE_BYTES: usize = 29;
const CPU_WRITES_IN_AIR: usize = 30;
const CPU_WRITES_NO_COPY: usize = 31;
const CLOSE_NOT_JUDGED: usize = 32;
#[cfg(feature = "diagnostics")]
const C_READS: usize = 33;
#[cfg(feature = "diagnostics")]
const C_EQUAL: usize = 34;
#[cfg(feature = "diagnostics")]
const C_DIFFERENT: usize = 35;
#[cfg(feature = "diagnostics")]
const C_NOT_HASHED: usize = 36;
#[cfg(feature = "diagnostics")]
const VERIFY_COPIES: usize = 37;
#[cfg(feature = "diagnostics")]
const VERIFY_EQUAL: usize = 38;
#[cfg(feature = "diagnostics")]
const VERIFY_DIFFERENT: usize = 39;
#[cfg(feature = "diagnostics")]
const VERIFY_SKIPPED: usize = 40;
const N: usize = 41;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(i: usize, n: u64) {
    EVER[i].fetch_add(n, Relaxed);
}

static SINCE: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const S_COPIES: usize = 0;
const S_RANGES: usize = 1;
const S_RANGES_MOST: usize = 2;
const S_BYTES: usize = 3;
const S_SPAN_BYTES: usize = 4;
const S_MICROS: usize = 5;
const S_MICROS_MOST: usize = 6;

#[cfg(feature = "diagnostics")]
static VERIFY_WAITING: AtomicBool = AtomicBool::new(false);

pub(crate) fn created(start: usize, len: usize, coherent: bool) {
    let rb = Arc::new(Readback::new(start, len, coherent));
    *rb.hash.lock().unwrap_or_else(|e| e.into_inner()) = title_hash(&rb);
    let end = start + len;
    let mut map = objects_mut();
    let over: Vec<usize> = map.range(..end).rev().take_while(|(s, r)| *s + r.len > start).map(|(s, _)| *s).collect();
    for s in over {
        if let Some(old) = map.remove(&s) {
            old.alive.store(false, Relaxed);
            add(OVER, 1);
        }
    }
    map.insert(start, rb);
    ANY.store(true, Relaxed);
    drop(map);
    add(MADE + usize::from(coherent), 1);
    add(MADE_BYTES + usize::from(coherent), len as u64);
    tracing::debug!(
        start = format_args!("{start:#x}"),
        len,
        heap = if coherent { "coherent" } else { "write-combined" },
        "a readback object: the GPU's, copied back behind its writers"
    );
}

pub(crate) fn at(start: usize) -> Option<Arc<Readback>> {
    if !ANY.load(Relaxed) {
        return None;
    }
    objects().get(&start).cloned()
}

pub(crate) fn of(start: usize, len: usize) -> Option<Arc<Readback>> {
    at(start).filter(|r| r.len == len)
}

pub(crate) fn released(start: usize) -> bool {
    if !ANY.load(Relaxed) {
        return false;
    }
    let Some(rb) = objects_mut().remove(&start) else { return false };
    rb.alive.store(false, Relaxed);
    add(RELEASED, 1);
    true
}

pub(super) struct Span {
    rb: Arc<Readback>,
    shadow: Arc<Shadow>,
    buffer: ID3D12Resource,
    ranges: Ranges,
    #[cfg(feature = "diagnostics")]
    verify: Option<([u8; 32], u64, u64)>,
}

pub(crate) struct Back {
    rb: Arc<Readback>,
    _shadow: Arc<Shadow>,
    buffer: ID3D12Resource,
    ranges: Ranges,
    frame: u64,
    #[cfg(feature = "diagnostics")]
    verify: Option<([u8; 32], u64, u64)>,
}

pub(super) fn copies(host: &Host, runs: &[&HostList], number: u64) -> Vec<Span> {
    if !ANY.load(Relaxed) {
        return Vec::new();
    }
    let apart = apart();
    let mut spans: Vec<(Arc<Shadow>, Arc<Readback>, Ranges)> = Vec::new();
    for run in runs {
        for (shadow, written) in run.readback_writes() {
            let Some(rb) = shadow.readback().cloned() else { continue };
            let ranges = object_ranges(rb.start, rb.len, [&written], apart);
            if ranges.is_empty() {
                continue;
            }
            match spans.iter_mut().find(|s| Arc::ptr_eq(&s.1, &rb)) {
                Some(s) => {
                    for &(from, to) in ranges.as_slice() {
                        s.2.add(from, to, apart);
                    }
                }
                None => spans.push((shadow, rb, ranges)),
            }
        }
    }
    if !spans.is_empty() {
        add(WRITER_SUBMISSIONS, 1);
    }
    let mut out = Vec::with_capacity(spans.len());
    for (shadow, rb, ranges) in spans {
        if !rb.alive.load(Relaxed) {
            continue;
        }
        let Some(buffer) = rb.buffer(host, number) else {
            add(NO_BUFFER, 1);
            continue;
        };
        out.push(Span {
            rb,
            shadow,
            buffer,
            ranges,
            #[cfg(feature = "diagnostics")]
            verify: None,
        });
    }
    #[cfg(feature = "diagnostics")]
    if VERIFY_WAITING.swap(false, Relaxed) {
        let all: Vec<Arc<Readback>> = objects().values().cloned().collect();
        for rb in all {
            let Some(v) = rb.verify.lock().unwrap_or_else(|e| e.into_inner()).take() else { continue };
            let copy = rb.copy.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
            let Some(shadow) = copy.filter(|_| !out.iter().any(|c| Arc::ptr_eq(&c.rb, &rb))) else {
                add(VERIFY_SKIPPED, 1);
                continue;
            };
            let Some(buffer) = rb.buffer(host, number) else {
                add(VERIFY_SKIPPED, 1);
                continue;
            };
            let mut ranges = Ranges::default();
            ranges.add(0, rb.len, true);
            out.push(Span { rb, shadow, buffer, ranges, verify: Some(v) });
        }
    }
    out
}

pub(super) fn record(list: &ID3D12GraphicsCommandList, copies: &[Span]) {
    if copies.is_empty() {
        return;
    }
    unsafe {
        list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }]);
        for c in copies {
            for &(from, to) in c.ranges.as_slice() {
                list.CopyBufferRegion(&c.buffer, from as u64, &c.shadow.buffer, from as u64, (to - from) as u64);
            }
        }
    }
}

pub(super) fn not_recorded(copies: &[Span]) {
    add(NO_LIST, copies.len() as u64);
}

pub(super) fn recorded(last: &HostList, copies: Vec<Span>, frame: u64) {
    if copies.is_empty() {
        return;
    }
    let mut backs = Vec::with_capacity(copies.len());
    for c in copies {
        #[cfg(feature = "diagnostics")]
        let compare = c.verify.is_some();
        #[cfg(not(feature = "diagnostics"))]
        let compare = false;
        if compare {
            #[cfg(feature = "diagnostics")]
            add(VERIFY_COPIES, 1);
        } else {
            add(COPIES, 1);
            add(COPY_BYTES, c.ranges.bytes() as u64);
            c.rb.sent.fetch_add(1, Relaxed);
            c.rb.in_air.lock().unwrap_or_else(|e| e.into_inner()).push_back(frame);
        }
        backs.push(Back {
            rb: c.rb,
            _shadow: c.shadow,
            buffer: c.buffer,
            ranges: c.ranges,
            frame,
            #[cfg(feature = "diagnostics")]
            verify: c.verify,
        });
    }
    last.defer_readback_backs(backs);
}

fn title_hash(rb: &Readback) -> Option<[u8; 32]> {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SCRATCH.with(|s| {
        let mut s = s.borrow_mut();
        s.resize(rb.len, 0);
        crate::host::read_title(rb.start as *const u8, &mut s).then(|| *blake3::hash(&s).as_bytes())
    })
}

pub(crate) fn land(backs: Vec<Back>) {
    let _zone = kelvaroq_tracy::zone!("copies back: readback objects land");
    let frame = crate::submission::frame::current();
    for back in backs {
        let rb = &back.rb;
        #[cfg(feature = "diagnostics")]
        if let Some(v) = back.verify {
            verify(&back, v);
            continue;
        }
        rb.in_air.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        let waited = frame.saturating_sub(back.frame);
        add(LATENCY_FRAMES, waited);
        EVER[LATENCY_MOST].fetch_max(waited, Relaxed);
        if !rb.alive.load(Relaxed) {
            add(GONE, 1);
            continue;
        }
        let Some((first, last)) = back.ranges.span() else { continue };
        let started = std::time::Instant::now();
        let mut data = std::ptr::null_mut();
        let read = D3D12_RANGE { Begin: first, End: last };
        if unsafe { back.buffer.Map(0, Some(&read), Some(&mut data)) }.is_err() || data.is_null() {
            add(NOT_MAPPED, 1);
            once!("a readback object's read-back buffer could not be mapped: not written");
            continue;
        }
        let ordered = seqlock();
        rb.landing_begins(ordered);
        crate::memory::watch::our_write(rb.start + first, last - first, || {
            land_ranges(back.ranges.as_slice(), |from, len| {
                crate::host::write_mapped((rb.start + from) as *mut u8, unsafe { data.cast::<u8>().add(from) }, len);
            });
        });
        unsafe { back.buffer.Unmap(0, None) };
        let micros = started.elapsed().as_micros() as u64;
        let len = back.ranges.bytes();
        let ranges = back.ranges.as_slice().len() as u64;
        SINCE[S_COPIES].fetch_add(1, Relaxed);
        SINCE[S_RANGES].fetch_add(ranges, Relaxed);
        SINCE[S_RANGES_MOST].fetch_max(ranges, Relaxed);
        SINCE[S_BYTES].fetch_add(len as u64, Relaxed);
        SINCE[S_SPAN_BYTES].fetch_add((last - first) as u64, Relaxed);
        SINCE[S_MICROS].fetch_add(micros, Relaxed);
        SINCE[S_MICROS_MOST].fetch_max(micros, Relaxed);
        rb.landing_ends(title_hash(rb), ordered);
        rb.landed_sent.store(back.frame + 1, Relaxed);
        #[cfg(feature = "diagnostics")]
        rb.landings.fetch_add(1, Relaxed);
        add(LANDED, 1);
        add(LANDED_BYTES, len as u64);
    }
}

fn land_ranges(ranges: &[(usize, usize)], mut write: impl FnMut(usize, usize)) {
    for &(from, to) in ranges {
        write(from, to - from);
    }
}

pub(crate) fn line() {
    let s: [u64; 7] = std::array::from_fn(|i| SINCE[i].swap(0, Relaxed));
    let texture = crate::host::read_back_ring::line();
    if s[S_COPIES] == 0 {
        if let Some(texture) = texture {
            tracing::info!("readback objects landed since the last line: none; {texture}");
        }
        return;
    }
    tracing::info!(
        "readback objects landed since the last line (KELVAROQ_READBACK_RANGES {}): copies {}, ranges {} (most in one \
         copy {}), {:.3} MB written of {:.3} MB from each copy's lowest byte to its highest ({:.3} MB between ranges left \
         as they are); the landings took {:.2} ms (mean {:.1} us, most {} us){}",
        if apart() { "on: the ranges apart" } else { "off: one span per copy" },
        s[S_COPIES],
        s[S_RANGES],
        s[S_RANGES_MOST],
        s[S_BYTES] as f64 / 1e6,
        s[S_SPAN_BYTES] as f64 / 1e6,
        s[S_SPAN_BYTES].saturating_sub(s[S_BYTES]) as f64 / 1e6,
        s[S_MICROS] as f64 / 1e3,
        s[S_MICROS] as f64 / s[S_COPIES] as f64,
        s[S_MICROS_MOST],
        texture.map_or_else(String::new, |t| format!("; {t}")),
    );
}

pub(crate) fn sent_up(rb: &Readback, bytes: &[u8]) {
    rb.uploaded(*blake3::hash(bytes).as_bytes(), seqlock());
}

pub(crate) fn locked(rb: &Readback, read: bool) {
    if !read {
        add(WRITE_LOCKS, 1);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::debug!(
                start = format_args!("{:#x}", rb.start),
                len = rb.len,
                "readback objects: a lock that may write on one (its close sends a CPU write up; said once; counted)"
            );
        });
        return;
    }
    let in_air = rb.in_air.lock().unwrap_or_else(|e| e.into_inner()).front().copied();
    let landed = rb.landed_sent.load(Relaxed);
    let frame = crate::submission::frame::current();
    let found = match (landed, in_air) {
        (0, None) => {
            add(READ_NEVER, 1);
            3
        }
        (0, Some(_)) => {
            add(READ_NOTHING, 1);
            2
        }
        (_, Some(_)) => {
            let age = frame.saturating_sub(landed - 1).clamp(1, 3);
            add(READ_IN_AIR + age as usize - 1, 1);
            1
        }
        (_, None) => {
            add(READ_CURRENT, 1);
            0
        }
    };
    #[cfg(feature = "diagnostics")]
    {
        rb.reads[found].fetch_add(1, Relaxed);
        check(rb, in_air.is_none(), frame);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = found;
}

pub(crate) fn closing(rb: &Readback) {
    add(CLOSES, 1);
    match rb.judge(|| title_hash(rb), || (), seqlock()) {
        Judged::Not => {
            add(CLOSE_NOT_JUDGED, 1);
            return;
        }
        Judged::Same(..) => {
            add(CLOSE_UNCHANGED, 1);
            return;
        }
        Judged::Differs(..) => {}
    }
    add(CPU_WRITES, 1);
    add(CPU_WRITE_BYTES, rb.len as u64);
    #[cfg(feature = "diagnostics")]
    rb.cpu_writes.fetch_add(1, Relaxed);
    if !rb.in_air.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        add(CPU_WRITES_IN_AIR, 1);
    }
    if !crate::memory::shadow::readback_written(rb.start as u64) {
        add(CPU_WRITES_NO_COPY, 1);
    }
}

#[cfg(feature = "diagnostics")]
fn check(rb: &Readback, nothing_in_air: bool, frame: u64) {
    if rb.checked.swap(frame + 1, Relaxed) == frame + 1 {
        return;
    }
    add(C_READS, 1);
    let (have, seq, same) = match rb.judge(|| title_hash(rb), || (), seqlock()) {
        Judged::Not => {
            add(C_NOT_HASHED, 1);
            return;
        }
        Judged::Same(have, seq) => (have, seq, Some(true)),
        Judged::Differs(have, seq, left) => (have, seq, left.then_some(false)),
    };
    const VERIFY_EVERY: u64 = 8;
    let last = rb.verified.load(Relaxed);
    if nothing_in_air && (last == 0 || frame + 1 >= last + VERIFY_EVERY) {
        rb.verified.store(frame + 1, Relaxed);
        *rb.verify.lock().unwrap_or_else(|e| e.into_inner()) = Some((have, seq, rb.sent.load(Relaxed)));
        VERIFY_WAITING.store(true, Relaxed);
    }
    match same {
        None => add(C_NOT_HASHED, 1),
        Some(true) => add(C_EQUAL, 1),
        Some(false) => {
            add(C_DIFFERENT, 1);
            if !rb.said.swap(true, Relaxed) {
                tracing::debug!(
                    start = format_args!("{:#x}", rb.start),
                    len = rb.len,
                    "readback objects checked: title memory at a read lock differs from what the layer last left \
                     there (said once per object)"
                );
            }
        }
    }
}

#[cfg(feature = "diagnostics")]
fn verify(back: &Back, (hash, seq, sent): ([u8; 32], u64, u64)) {
    let rb = &back.rb;
    if !rb.alive.load(Relaxed) || rb.seq.load(Acquire) != seq || rb.sent.load(Relaxed) != sent {
        add(VERIFY_SKIPPED, 1);
        return;
    }
    let mut data = std::ptr::null_mut();
    let read = D3D12_RANGE { Begin: 0, End: rb.len };
    if unsafe { back.buffer.Map(0, Some(&read), Some(&mut data)) }.is_err() || data.is_null() {
        add(VERIFY_SKIPPED, 1);
        return;
    }
    let card = *blake3::hash(unsafe { std::slice::from_raw_parts(data.cast::<u8>().cast_const(), rb.len) }).as_bytes();
    unsafe { back.buffer.Unmap(0, None) };
    if card == hash {
        add(VERIFY_EQUAL, 1);
    } else {
        add(VERIFY_DIFFERENT, 1);
        static SAID: Mutex<Vec<usize>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&rb.start) {
            said.push(rb.start);
            tracing::warn!(
                start = format_args!("{:#x}", rb.start),
                len = rb.len,
                "readback objects checked: the card's bytes differ from title memory at a read lock with no copy in \
                 the air (said once per object)"
            );
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(super) fn report(frames: f64) {
    static LAST: Mutex<[u64; N]> = Mutex::new([0; N]);
    let ever: [u64; N] = std::array::from_fn(|i| EVER[i].load(Relaxed));
    let d: [u64; N] = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::array::from_fn(|i| ever[i] - last[i]);
        *last = ever;
        d
    };
    let per = |i: usize| d[i] as f64 / frames;
    let mb = |i: usize| d[i] as f64 / 1e6 / frames;
    #[derive(Default)]
    struct Group {
        n: u64,
        sent: u64,
        landed: u64,
        reads: [u64; FOUND],
        cpu: u64,
    }
    let mut groups: BTreeMap<(bool, usize), Group> = BTreeMap::new();
    let mut now = [(0u64, 0u64); 2];
    for rb in objects().values() {
        let g = groups.entry((rb.coherent, rb.len)).or_default();
        g.n += 1;
        g.sent += rb.sent.load(Relaxed);
        g.landed += rb.landings.load(Relaxed);
        for (i, r) in rb.reads.iter().enumerate() {
            g.reads[i] += r.load(Relaxed);
        }
        g.cpu += rb.cpu_writes.load(Relaxed);
        let h = &mut now[usize::from(rb.coherent)];
        h.0 += 1;
        h.1 += rb.len as u64;
    }
    let landed = d[LANDED] + d[GONE] + d[NOT_MAPPED];
    tracing::debug!(
        "  copies back of readback objects (the GPU's from their creation, copied back behind the submissions that \
         write them; never refreshed or asked about): now {} in the coherent heap ({:.3} MB), {} in the write-combined \
         heap ({:.3} MB); since the start made {} / {} ({:.2} / {:.2} MB), released {}, let go under a creation over them \
         {} (expected 0). Per frame: submissions writing one {:.1}; copies {:.1} ({:.3} MB); not made: no read-back \
         buffer {:.2}, no list {:.2}; read-back buffers made {:.2} ({:.3} MB); landed {:.1} ({:.3} MB), frames from send \
         to landing mean {:.2} (most since the start {}); not written: released {:.2}, not mapped {:.2}",
        now[1].0,
        now[1].1 as f64 / 1e6,
        now[0].0,
        now[0].1 as f64 / 1e6,
        ever[MADE + 1],
        ever[MADE],
        ever[MADE_BYTES + 1] as f64 / 1e6,
        ever[MADE_BYTES] as f64 / 1e6,
        ever[RELEASED],
        ever[OVER],
        per(WRITER_SUBMISSIONS),
        per(COPIES),
        mb(COPY_BYTES),
        per(NO_BUFFER),
        per(NO_LIST),
        per(BUFFERS),
        mb(BUFFER_BYTES),
        per(LANDED),
        mb(LANDED_BYTES),
        if landed > 0 { d[LATENCY_FRAMES] as f64 / landed as f64 } else { 0.0 },
        ever[LATENCY_MOST],
        per(GONE),
        per(NOT_MAPPED),
    );
    tracing::debug!(
        "  readback objects' locks per frame: read locks {:.2}: every copy sent had landed (the newest GPU write \
         handed back) {:.2}, a newer copy in the air (the last landed handed back, its copy sent up to 1 frame before \
         {:.2}, 2 {:.2}, 3 or more {:.2}), a copy in the air and none landed {:.2}, no copy ever sent (the GPU never \
         wrote it) {:.2}; locks that may write {:.2} (since the start {}); at a lock's close {:.2}: title memory as the \
         layer left it {:.2}, a CPU write found and the object sent up whole {:.2} ({:.3} MB; of them with a copy in the \
         air {:.2}, before its card copy was made {:.2}), not judged {:.2}; the read waits for no copy (0 ms); since the \
         start {} read locks, {} with a copy in the air, {} CPU writes found",
        per(READ_CURRENT)
            + per(READ_IN_AIR)
            + per(READ_IN_AIR + 1)
            + per(READ_IN_AIR + 2)
            + per(READ_NOTHING)
            + per(READ_NEVER),
        per(READ_CURRENT),
        per(READ_IN_AIR),
        per(READ_IN_AIR + 1),
        per(READ_IN_AIR + 2),
        per(READ_NOTHING),
        per(READ_NEVER),
        per(WRITE_LOCKS),
        ever[WRITE_LOCKS],
        per(CLOSES),
        per(CLOSE_UNCHANGED),
        per(CPU_WRITES),
        mb(CPU_WRITE_BYTES),
        per(CPU_WRITES_IN_AIR),
        per(CPU_WRITES_NO_COPY),
        per(CLOSE_NOT_JUDGED),
        (READ_CURRENT..=READ_NEVER).map(|i| ever[i]).sum::<u64>(),
        (READ_IN_AIR..=READ_NOTHING).map(|i| ever[i]).sum::<u64>(),
        ever[CPU_WRITES],
    );
    for ((coherent, len), g) in &groups {
        tracing::debug!(
            "  readback objects of {len} B in the {} heap: {} now; since their making copies sent {}, landed {}; read \
             locks {} (every copy landed {}, a newer copy in the air {}, a copy in the air and none landed {}, never \
             written {}); CPU writes found at a lock's close {}",
            if *coherent { "coherent" } else { "write-combined" },
            g.n,
            g.sent,
            g.landed,
            g.reads.iter().sum::<u64>(),
            g.reads[0],
            g.reads[1],
            g.reads[2],
            g.reads[3],
            g.cpu,
        );
    }
    tracing::debug!(
        "  readback objects checked per frame, read locks judged (once a frame per \
         object) {:.2}: title memory against what the layer last left there: equal {:.2}, different {:.2}, not \
         hashed {:.2}; copies that only compare {:.2}: the card's bytes equal to title memory at the read {:.2}, \
         different {:.2} (expected 0), not judged {:.2}; since the start {} judged, {} different, {} compares, {} \
         the card different",
        per(C_READS),
        per(C_EQUAL),
        per(C_DIFFERENT),
        per(C_NOT_HASHED),
        per(VERIFY_COPIES),
        per(VERIFY_EQUAL),
        per(VERIFY_DIFFERENT),
        per(VERIFY_SKIPPED),
        ever[C_READS],
        ever[C_DIFFERENT],
        ever[VERIFY_EQUAL] + ever[VERIFY_DIFFERENT],
        ever[VERIFY_DIFFERENT],
    );
}
