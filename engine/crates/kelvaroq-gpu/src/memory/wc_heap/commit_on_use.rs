// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_DECOMMIT, VirtualAlloc, VirtualFree};

const PAGE: usize = 4096;

static ALLOCATOR: AtomicUsize = AtomicUsize::new(0);
static RANGE: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static PROTECT: AtomicUsize = AtomicUsize::new(0);
static LIVE: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const COMMITS: usize = 4;
const COMMIT_NS: usize = 5;
const DECOMMITS: usize = 6;
const DECOMMIT_NS: usize = 7;

pub(crate) const SMALL: usize = 64 << 10;
pub(crate) const BLOCK: usize = 64 << 10;

static TOUCH: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const DEFERRED: usize = 0;
const TOUCHES: usize = 1;
const TOUCHED_BYTES: usize = 2;
const KERNEL_BYTES: usize = 3;

pub fn touch_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = chosen(std::env::var("KELVAROQ_WC_COMMIT_ON_TOUCH").ok().as_deref());
        tracing::info!(
            on,
            "write-combined heap: an allocation over {} KiB {} (KELVAROQ_WC_COMMIT_ON_TOUCH=1: committed at its first \
             touch)",
            SMALL >> 10,
            if on { "is committed at its first touch, 64 KiB at a time" } else { "is committed whole when handed out" }
        );
        on
    })
}

fn chosen(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

pub(crate) fn touch_figures() -> [u64; 4] {
    TOUCH.each_ref().map(|c| c.load(Relaxed))
}

pub(crate) fn touch_block(page: usize, at: usize, len: usize) -> (usize, usize) {
    let (start, end) = (at & !(PAGE - 1), (at + len).next_multiple_of(PAGE));
    if page < start || page >= end {
        return (page, page + PAGE);
    }
    let block = page & !(BLOCK - 1);
    (block.max(start), (block + BLOCK).min(end))
}

pub(crate) fn before_kernel_write(at: usize, len: usize) {
    let (base, end) = (RANGE[0].load(Relaxed), RANGE[1].load(Relaxed));
    if base == 0 || len == 0 || !touch_on() {
        return;
    }
    let from = (at & !(PAGE - 1)).max(base);
    let to = at.saturating_add(len).next_multiple_of(PAGE).min(end);
    if from >= to {
        return;
    }
    let commit = || unsafe { VirtualAlloc(from as *const _, to - from, MEM_COMMIT, PROTECT.load(Relaxed) as u32) };
    let mut done = commit();
    if done.is_null() {
        let first = std::cell::Cell::new(Some(crate::memory::commit::last_code()));
        done = crate::memory::commit::for_title("a kernel write into the write-combined heap", (to - from) as u64, || {
            if let Some(code) = first.take() {
                return Err(code);
            }
            let d = commit();
            if d.is_null() { Err(crate::memory::commit::last_code()) } else { Ok(d) }
        })
        .unwrap_or(std::ptr::null_mut());
    }
    if done.is_null() {
        COUNTS[3].fetch_add(1, Relaxed);
    } else {
        TOUCH[KERNEL_BYTES].fetch_add((to - from) as u64, Relaxed);
    }
}
static FIGURES_FRAME: AtomicU64 = AtomicU64::new(0);

pub fn arm(allocator: usize) {
    ALLOCATOR.store(allocator, Relaxed);
}

pub fn on_demand(kind: u32, flags: u64, protect: u32) -> bool {
    ALLOCATOR.load(Relaxed) != 0 && crate::memory::regions::is_wc_heap(kind, flags, protect)
}

pub fn reserved(base: usize, len: usize, protect: u32) {
    PROTECT.store(protect as usize, Relaxed);
    RANGE[1].store(base + len, Relaxed);
    RANGE[0].store(base, Relaxed);
    crate::memory::commit::start();
    touch_on();
    install();
}

fn in_range(at: usize) -> bool {
    let base = RANGE[0].load(Relaxed);
    base != 0 && base <= at && at < RANGE[1].load(Relaxed)
}

fn live() -> std::sync::MutexGuard<'static, BTreeMap<usize, usize>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn allocated(allocator: usize, at: usize, len: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    let len = len.max(1);
    let (from, to) = (at & !(PAGE - 1), (at + len).next_multiple_of(PAGE));
    let mut live = live();
    live.insert(at, len);
    if len > SMALL && touch_on() {
        TOUCH[DEFERRED].fetch_add(1, Relaxed);
        let now = COUNTS[0].fetch_add((to - from) as u64, Relaxed) + (to - from) as u64;
        COUNTS[1].fetch_max(now, Relaxed);
        return;
    }
    let started = std::time::Instant::now();
    let commit = || unsafe { VirtualAlloc(from as *const _, to - from, MEM_COMMIT, PROTECT.load(Relaxed) as u32) };
    let mut done = commit();
    COUNTS[COMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
    COUNTS[COMMITS].fetch_add(1, Relaxed);
    if done.is_null() {
        let code = crate::memory::commit::last_code();
        drop(live);
        let first = std::cell::Cell::new(Some(code));
        done = crate::memory::commit::for_title("the write-combined heap's allocation", (to - from) as u64, || {
            if let Some(code) = first.take() {
                return Err(code);
            }
            let d = commit();
            if d.is_null() { Err(crate::memory::commit::last_code()) } else { Ok(d) }
        })
        .unwrap_or(std::ptr::null_mut());
        if done.is_null() {
            let error = std::io::Error::last_os_error();
            COUNTS[3].fetch_add(1, Relaxed);
            tracing::error!(at = format_args!("{at:#x}"), len, %error, "write-combined heap: an allocation's pages could not be committed");
            return;
        }
    }
    let now = COUNTS[0].fetch_add((to - from) as u64, Relaxed) + (to - from) as u64;
    COUNTS[1].fetch_max(now, Relaxed);
}

pub fn freeing(allocator: usize, at: usize) {
    if at == 0 || allocator != ALLOCATOR.load(Relaxed) || !in_range(at) {
        return;
    }
    let mut live = live();
    let Some(len) = live.remove(&at) else {
        return;
    };
    let below = live.range(..at).next_back().map_or(0, |(&a, &n)| a + n);
    let above = live.range(at..).next().map_or(usize::MAX, |(&a, _)| a);
    let from = (at & !(PAGE - 1)).max(below.next_multiple_of(PAGE));
    let to = (at + len).next_multiple_of(PAGE).min(above & !(PAGE - 1));
    COUNTS[0].fetch_sub(((at + len).next_multiple_of(PAGE) - (at & !(PAGE - 1))) as u64, Relaxed);
    if from < to {
        let started = std::time::Instant::now();
        unsafe { VirtualFree(from as *mut _, to - from, MEM_DECOMMIT) };
        COUNTS[DECOMMIT_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
        COUNTS[DECOMMITS].fetch_add(1, Relaxed);
    }
}

pub(crate) fn figures() -> Option<([u64; 4], [f64; 4])> {
    if RANGE[0].load(Relaxed) == 0 {
        return None;
    }
    let now = crate::submission::queue::presented();
    let frames = now.saturating_sub(FIGURES_FRAME.swap(now, Relaxed)).max(1) as f64;
    let per_frame = [COMMITS, COMMIT_NS, DECOMMITS, DECOMMIT_NS].map(|i| {
        let n = COUNTS[i].swap(0, Relaxed) as f64 / frames;
        if i == COMMIT_NS || i == DECOMMIT_NS { n / 1e6 } else { n }
    });
    Some((std::array::from_fn(|i| COUNTS[i].load(Relaxed)), per_frame))
}

fn install() {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn outside(info: *mut EXCEPTION_POINTERS) -> i32 {
        let r = unsafe { &*(*info).ExceptionRecord };
        if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION as NTSTATUS || r.NumberParameters < 2 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let (what, at) = (r.ExceptionInformation[0], r.ExceptionInformation[1]);
        if what > 1 || !in_range(at) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let page = at & !(PAGE - 1);
        let inside = if touch_on() {
            LIVE.try_lock().ok().and_then(|live| {
                live.range(..=at).next_back().filter(|&(&a, &n)| at < a + n).map(|(&a, &n)| (a, n))
            })
        } else {
            None
        };
        let (from, to) = inside.map_or((page, page + PAGE), |(a, n)| touch_block(page, a, n));
        let commit =
            || unsafe { !VirtualAlloc(from as *const _, to - from, MEM_COMMIT, PROTECT.load(Relaxed) as u32).is_null() };
        if !crate::memory::commit::in_handler(commit) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        if inside.is_some() {
            TOUCH[TOUCHES].fetch_add(1, Relaxed);
            TOUCH[TOUCHED_BYTES].fetch_add((to - from) as u64, Relaxed);
            return EXCEPTION_CONTINUE_EXECUTION;
        }
        if COUNTS[2].fetch_add(1, Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                code = format_args!("{:#x}", r.ExceptionAddress as usize),
                write = what == 1,
                "write-combined heap: an access outside a live allocation, its page committed"
            );
        }
        EXCEPTION_CONTINUE_EXECUTION
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        AddVectoredExceptionHandler(1, Some(outside));
    });
}
