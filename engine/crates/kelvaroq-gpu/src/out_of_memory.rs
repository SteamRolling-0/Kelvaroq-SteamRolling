// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(not(feature = "diagnostics"))]
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static ON_OUT_OF_MEMORY: AtomicUsize = AtomicUsize::new(0);

static ON_REFUSED_WAIT: AtomicUsize = AtomicUsize::new(0);

pub(crate) const AGAIN_MOST: Duration = Duration::from_secs(5);

static AGAIN_MET: AtomicU64 = AtomicU64::new(0);
static AGAIN_FAILED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn on_refused_wait(wait: fn(u64)) {
    ON_REFUSED_WAIT.store(wait as usize, Ordering::Release);
}

pub(crate) fn asked_again() -> (u64, u64) {
    (AGAIN_MET.load(Ordering::Relaxed), AGAIN_FAILED.load(Ordering::Relaxed))
}

pub(crate) fn ask_again(size: usize, most: Duration, mut ask: impl FnMut() -> *mut u8) -> *mut u8 {
    if FALLIBLE.with(std::cell::Cell::get) || ASKING.with(std::cell::Cell::get) {
        return std::ptr::null_mut();
    }
    let wait = ON_REFUSED_WAIT.load(Ordering::Acquire);
    if wait == 0 || !explained(size) {
        return std::ptr::null_mut();
    }
    let wait: fn(u64) = unsafe { std::mem::transmute::<usize, fn(u64)>(wait) };
    ASKING.with(|c| c.set(true));
    let began = Instant::now();
    let mut got: *mut u8 = std::ptr::null_mut();
    while got.is_null() && began.elapsed() < most {
        wait(size as u64);
        got = ask();
    }
    ASKING.with(|c| c.set(false));
    let count = if got.is_null() { &AGAIN_FAILED } else { &AGAIN_MET };
    count.fetch_add(1, Ordering::Relaxed);
    got
}

pub(crate) fn served(size: usize, first: *mut u8, again: impl FnMut() -> *mut u8) -> *mut u8 {
    if !first.is_null() {
        return first;
    }
    let got = ask_again(size, AGAIN_MOST, again);
    if got.is_null() {
        refused(size);
    }
    got
}

pub fn on_out_of_memory(report: fn(u64) -> !) {
    ON_OUT_OF_MEMORY.store(report as usize, Ordering::Release);
}

pub(crate) fn refused(size: usize) {
    if FALLIBLE.with(std::cell::Cell::get) {
        return;
    }
    let report = ON_OUT_OF_MEMORY.load(Ordering::Acquire);
    if report == 0 || !explained(size) {
        return;
    }
    let report: fn(u64) -> ! = unsafe { std::mem::transmute::<usize, fn(u64) -> !>(report) };
    report(size as u64)
}

thread_local! {
    static FALLIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ASKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn fallible<T>(f: impl FnOnce() -> T) -> T {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            FALLIBLE.with(|c| c.set(self.0));
        }
    }
    let _reset = Reset(FALLIBLE.with(|c| c.replace(true)));
    f()
}

pub fn out_of_memory_now(size: usize) -> ! {
    let report = ON_OUT_OF_MEMORY.load(Ordering::Acquire);
    if report != 0 {
        let report: fn(u64) -> ! = unsafe { std::mem::transmute::<usize, fn(u64) -> !>(report) };
        report(size as u64)
    }
    std::alloc::handle_alloc_error(std::alloc::Layout::array::<u8>(size.max(1)).unwrap_or(std::alloc::Layout::new::<u8>()))
}

fn explained(size: usize) -> bool {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let known = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
    !known || size as u64 <= m.ullTotalPageFile
}

pub fn out_of_memory_for_test(bytes: usize) {
    refused(bytes);
}

#[cfg(not(feature = "diagnostics"))]
struct Guarded;

#[cfg(not(feature = "diagnostics"))]
unsafe impl GlobalAlloc for Guarded {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let at = served(layout.size(), unsafe { crate::heap::alloc(layout) }, || unsafe { crate::heap::alloc(layout) });
        if !at.is_null() {
            counted(layout.size(), true);
        }
        at
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let at = served(layout.size(), unsafe { crate::heap::alloc_zeroed(layout) }, || unsafe {
            crate::heap::alloc_zeroed(layout)
        });
        if !at.is_null() {
            counted(layout.size(), true);
        }
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { crate::heap::dealloc(at, layout) };
        counted(layout.size(), false);
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let moved = served(size, unsafe { crate::heap::realloc(at, layout, size) }, || unsafe {
            crate::heap::realloc(at, layout, size)
        });
        if !moved.is_null() {
            counted(layout.size(), false);
            counted(size, true);
        }
        moved
    }
}

#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: Guarded = Guarded;

#[cfg(not(feature = "diagnostics"))]
pub(crate) fn system_block(layout: Layout, zeroed: bool) -> *mut u8 {
    let ask = || unsafe { if zeroed { System.alloc_zeroed(layout) } else { System.alloc(layout) } };
    let at = served(layout.size(), ask(), ask);
    if !at.is_null() {
        counted(layout.size(), true);
    }
    at
}

static COUNTING: AtomicBool = AtomicBool::new(false);

const SHARDS: usize = 16;

#[repr(align(64))]
struct Shard(AtomicI64);

static HANDED_OUT: [Shard; SHARDS] = [const { Shard(AtomicI64::new(0)) }; SHARDS];

#[cfg_attr(feature = "diagnostics", allow(dead_code))]
fn counted(bytes: usize, handed: bool) {
    if !COUNTING.load(Ordering::Relaxed) {
        return;
    }
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() } as usize;
    let bytes = bytes as i64;
    let delta = if handed { bytes } else { -bytes };
    let shard = &HANDED_OUT[(thread >> 2) % SHARDS].0;
    shard.fetch_add(delta, Ordering::Relaxed);
}

pub(crate) fn count_engine_heap() {
    COUNTING.store(true, Ordering::Relaxed);
}

pub(crate) fn engine_heap_bytes() -> Option<u64> {
    if cfg!(feature = "diagnostics") || !COUNTING.load(Ordering::Relaxed) {
        return None;
    }
    let sum: i64 = HANDED_OUT.iter().map(|s| s.0.load(Ordering::Relaxed)).sum();
    Some(sum.max(0) as u64)
}
