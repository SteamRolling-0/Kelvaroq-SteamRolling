// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod aliases;
mod objects;
mod report;

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{regions, safe_copy::how, shadow};
use report::{Interval, Volume};

pub(crate) use aliases::{created, dropped, remapped};
pub(crate) use objects::sent;

const SWITCH: &str = "KELVAROQ_UMA_PATHS_CENSUS";

fn requested(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

#[inline]
fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var_os(SWITCH).as_deref()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Caller {
    Announcement,
    Object,
    AtClose,
    Refresh,
    Kept,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Title,
    Execute,
    Layer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Path {
    Heap,
    View,
    Guard,
    Known,
    Destination,
    Changing,
    Busy,
    Open,
    Untracked,
    Fault,
    Unsupported,
}

thread_local! {
    static CALLER: Cell<Caller> = const { Cell::new(Caller::Other) };
    static ROLE: Cell<Role> = Cell::new(if std::thread::current().name().is_some_and(|s| s.starts_with("kelvaroq-")) {
        Role::Layer
    } else {
        Role::Title
    });
    static FALLBACK: Cell<Path> = const { Cell::new(Path::Unsupported) };
    static GRAPHICS: RefCell<Graphics> = RefCell::default();
    static SLOT: usize = NEXT.fetch_add(1, Relaxed) % SLOTS;
}

pub(crate) struct Scope(Caller);

impl Drop for Scope {
    fn drop(&mut self) {
        CALLER.set(self.0);
    }
}

#[inline]
pub(crate) fn scope(caller: Caller) -> Option<Scope> {
    enabled().then(|| Scope(CALLER.replace(caller)))
}

#[inline]
pub(crate) fn closing(closed: bool) -> Option<Scope> {
    if closed { scope(Caller::AtClose) } else { None }
}

#[inline]
pub(crate) fn kept(read: impl FnOnce()) {
    let _scope = scope(Caller::Kept);
    read();
}

#[inline]
pub(crate) fn execute() {
    if enabled() && ROLE.get() != Role::Layer {
        ROLE.set(Role::Execute);
    }
}

fn reason(why: usize) -> Path {
    match why {
        0 => Path::Destination,
        2 => Path::Changing,
        3 => Path::Busy,
        4 => Path::Open,
        5 => Path::Untracked,
        _ => Path::Unsupported,
    }
}

#[inline]
pub(crate) fn fallback(why: usize) {
    if enabled() {
        FALLBACK.set(reason(why));
    }
}

#[inline]
pub(crate) fn direct(src: *const u8, len: usize, way: u8, copy: impl FnOnce() -> bool) -> bool {
    if !enabled() {
        return copy();
    }
    let path = match way {
        how::HEAPS => Path::Heap,
        how::VIEWS => Path::View,
        how::GUARDS => Path::Guard,
        _ => Path::Known,
    };
    let start = Instant::now();
    let ok = copy();
    let ns = start.elapsed().as_nanos() as u64;
    if !ok {
        FALLBACK.set(Path::Fault);
    }
    record(src as usize, len, ns, path);
    ok
}

#[inline]
pub(crate) fn kernel(src: *const u8, len: usize, copy: impl FnOnce() -> i32) -> i32 {
    if !enabled() {
        return copy();
    }
    let path = FALLBACK.replace(Path::Unsupported);
    let start = Instant::now();
    let result = copy();
    let ns = start.elapsed().as_nanos() as u64;
    record(src as usize, len, ns, path);
    result
}

#[derive(Default)]
struct Graphics {
    generation: usize,
    runs: Vec<(u64, u64)>,
}

static GENERATION: AtomicUsize = AtomicUsize::new(1);

#[inline]
pub(crate) fn reservation() {
    if enabled() {
        GENERATION.fetch_add(1, std::sync::atomic::Ordering::Release);
    }
}

impl Graphics {
    fn overlap(&self, at: u64, len: u64) -> u64 {
        let end = at.saturating_add(len);
        self.runs
            .iter()
            .take_while(|&&(lo, _)| lo < end)
            .map(|&(lo, hi)| hi.min(end).saturating_sub(at.max(lo)))
            .sum()
    }
}

const SLOTS: usize = 32;
static NEXT: AtomicUsize = AtomicUsize::new(0);
static COUNTS: [Mutex<Interval>; SLOTS] = [const { Mutex::new(Interval::EMPTY) }; SLOTS];

fn count(f: impl FnOnce(&mut Interval)) {
    f(&mut COUNTS[SLOT.with(|i| *i)]
        .lock()
        .unwrap_or_else(|e| e.into_inner()));
}

fn record(at: usize, len: usize, ns: u64, path: Path) {
    let graphics = GRAPHICS.with_borrow_mut(|cache| {
        let generation = GENERATION.load(std::sync::atomic::Ordering::Acquire);
        if cache.generation != generation {
            cache.runs = regions::graphics_heap();
            cache.generation = generation;
        }
        cache.overlap(at as u64, len as u64)
    });
    count(|c| c.read(CALLER.get(), ROLE.get(), path, len as u64, ns, graphics));
}

fn small(bytes: u64, held: bool, card: bool) -> bool {
    !held && !card && bytes.div_ceil(1 << 16) < (shadow::CARD_LEAST >> 16)
}

fn view(copy: &shadow::Shadow, address: u64, bytes: u64) -> Volume {
    let bytes = bytes.min(copy.left(address));
    if bytes != 0 && small(copy.span().1, copy.only_held(), copy.carded()) {
        Volume { calls: 1, bytes }
    } else {
        Volume::default()
    }
}

#[inline]
pub(crate) fn bound(copy: &shadow::Shadow, address: u64, bytes: u64) {
    root(copy, address, 0, bytes);
}

#[inline]
pub(crate) fn root(copy: &shadow::Shadow, address: u64, size: u64, available: u64) {
    if enabled() {
        let bytes = if size == 0 {
            available
        } else {
            size.min(available)
        };
        let v = view(copy, address, bytes);
        if v.calls != 0 {
            count(|c| c.views += v);
        }
    }
}

#[inline]
pub(crate) fn indexed<'a, I>(slots: impl FnOnce() -> I)
where
    I: Iterator<Item = &'a (Arc<shadow::Shadow>, u64, u64)>,
{
    if enabled() {
        let mut views = Volume::default();
        for (copy, start, end) in slots() {
            views += view(copy, *start, end.saturating_sub(*start));
        }
        count(|c| c.indexed += views);
    }
}

fn drain() -> Interval {
    let mut total = Interval::EMPTY;
    for slot in &COUNTS {
        let mut c = slot.lock().unwrap_or_else(|e| e.into_inner());
        total.merge(&c);
        *c = Interval::EMPTY;
    }
    total
}

fn tick(clock: &mut Option<(Instant, u64)>, now: Instant) -> Option<u64> {
    let (since, frames) = clock.get_or_insert((now, 0));
    *frames += 1;
    if now.duration_since(*since) < Duration::from_secs(5) {
        return None;
    }
    let n = *frames;
    *clock = Some((now, 0));
    Some(n)
}

#[inline]
pub(crate) fn frame(now: Instant) {
    if !enabled() {
        return;
    }
    static CLOCK: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let Some(n) = tick(&mut CLOCK.lock().unwrap_or_else(|e| e.into_inner()), now) else {
        return;
    };
    let line = drain().line(n, objects::drain(), aliases::drain());
    tracing::info!(target: "kelvaroq_gpu::uma_paths", "{line}");
}
