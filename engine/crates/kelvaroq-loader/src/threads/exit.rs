// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading as threading;

use crate::thread_halt::{BATCH, end_in_batches};
use crate::{DLL_PROCESS_DETACH, LoadedImage};

const GUARD_MS: u32 = 5_000;
const SEARCH_ROUNDS: usize = 4;

static UNDER_WAY: AtomicBool = AtomicBool::new(false);
static GUARD: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" {
    fn atexit(function: extern "C" fn()) -> i32;
}

pub(super) fn under_way() -> bool {
    UNDER_WAY.load(Ordering::Acquire)
}

pub(super) fn register() {
    unsafe { atexit(on_exit) };
}

extern "C" fn on_exit() {
    let attached: Vec<Arc<LoadedImage>> = super::with_list(|list| {
        list.iter_mut().filter_map(|l| std::mem::take(&mut l.attached).then(|| Arc::clone(&l.image))).collect()
    });
    let (dlls, executables): (Vec<_>, Vec<_>) = attached.into_iter().rev().partition(|i| i.info().is_dll());
    tracing::info!(
        target: "kelvaroq_loader::threads",
        images = dlls.len() + executables.len(),
        "process exit: ending other threads, detaching title images"
    );
    UNDER_WAY.store(true, Ordering::Release);
    start_guard();
    end_other_threads();
    for image in dlls.iter().chain(&executables) {
        let _ = unsafe { image.notify(DLL_PROCESS_DETACH, std::ptr::without_provenance_mut(1), true) };
    }
}

fn end_process() -> ! {
    unsafe { threading::TerminateProcess(threading::GetCurrentProcess(), 0) };
    unreachable!("TerminateProcess returned")
}

fn start_guard() {
    let _ = std::thread::Builder::new().spawn(|| {
        GUARD.store(unsafe { threading::GetCurrentThreadId() }, Ordering::Release);
        unsafe { threading::Sleep(GUARD_MS) };
        end_process();
    });
    let deadline = Instant::now() + Duration::from_millis(u64::from(GUARD_MS));
    while GUARD.load(Ordering::Acquire) == 0 {
        if Instant::now() > deadline {
            end_process();
        }
        std::thread::yield_now();
    }
}

fn end_other_threads() {
    let doomed: &[HANDLE] = open_threads_to_end().leak();
    end_in_batches(doomed, BATCH, end, |_| ());
}

fn open_threads_to_end() -> Vec<HANDLE> {
    let (me, process) =
        unsafe { (threading::GetCurrentThreadId(), threading::GetCurrentProcessId()) };
    let mut seen = HashSet::from([me, GUARD.load(Ordering::Acquire)]);
    let mut doomed = Vec::new();
    for _ in 0..SEARCH_ROUNDS {
        let Some(listed) = super::thread_ids_of(process) else {
            break;
        };
        let mut fresh = listed.into_iter().filter(|&id| seen.insert(id)).peekable();
        if fresh.peek().is_none() {
            break;
        }
        doomed.extend(fresh.filter_map(open_to_end));
    }
    doomed
}

fn open_to_end(id: u32) -> Option<HANDLE> {
    let access = threading::THREAD_TERMINATE | threading::THREAD_QUERY_INFORMATION;
    let thread = unsafe { threading::OpenThread(access, 0, id) };
    if thread.is_null() {
        return None;
    }
    if unsafe { super::notice::starts_in(thread, c"ntdll.dll".as_ptr().cast()) } {
        unsafe { CloseHandle(thread) };
        return None;
    }
    Some(thread)
}

fn end(thread: &HANDLE) {
    unsafe {
        threading::TerminateThread(*thread, 0);
        CloseHandle(*thread);
    }
}
