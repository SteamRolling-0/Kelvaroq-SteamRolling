// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};

type Join = unsafe extern "system" fn(task: *const u16, index: *mut u32) -> HANDLE;
type Leave = unsafe extern "system" fn(member: HANDLE) -> i32;
type Export = unsafe extern "system" fn() -> isize;

struct Avrt {
    join: Join,
    leave: Leave,
}

fn avrt() -> Option<&'static Avrt> {
    static AVRT: OnceLock<Option<Avrt>> = OnceLock::new();
    AVRT.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        let module = unsafe {
            LoadLibraryExW(windows_sys::core::w!("avrt.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
        };
        if module.is_null() {
            return None;
        }
        let join = unsafe { GetProcAddress(module, c"AvSetMmThreadCharacteristicsW".as_ptr().cast()) }?;
        let leave = unsafe { GetProcAddress(module, c"AvRevertMmThreadCharacteristics".as_ptr().cast()) }?;
        unsafe {
            Some(Avrt {
                join: std::mem::transmute::<Export, Join>(join),
                leave: std::mem::transmute::<Export, Leave>(leave),
            })
        }
    })
    .as_ref()
}

pub(in crate::host) struct Membership(HANDLE, &'static Avrt);

impl Drop for Membership {
    fn drop(&mut self) {
        unsafe { (self.1.leave)(self.0) };
    }
}

pub(in crate::host) fn enter() -> Option<Membership> {
    schedule(enabled(), processors(), avrt())
}

pub(in crate::host) fn enter_recycler() -> Option<Membership> {
    let lean = super::super::lists::touched::lean().priority;
    recycler(enabled(), lean, processors(), avrt())
}

fn enabled() -> bool {
    std::env::var("KELVAROQ_QUEUE_THREAD_PRIORITY").map_or(true, |s| s.trim() != "0")
}

fn recycler(
    enabled: bool,
    lean: bool,
    processors: usize,
    avrt: Option<&'static Avrt>,
) -> Option<Membership> {
    schedule(enabled, processors, avrt.filter(|_| !lean))
}

fn processors() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let asked = std::env::var("KELVAROQ_QUEUE_PRIORITY_COUNT").ok();
        let usable = crate::platform::processors::usable();
        let pc = std::thread::available_parallelism().map_or(1, usize::from);
        let n = counted(asked.as_deref(), usable, pc);
        tracing::info!(
            counted = n,
            usable,
            pc,
            "queue workers: over 12 processors the multimedia scheduler's Games task, else above normal priority; \
             the processors counted are those the process may run on (KELVAROQ_QUEUE_PRIORITY_COUNT unset or \
             =usable; =pc the PC's)"
        );
        n
    })
}

fn counted(value: Option<&str>, usable: usize, pc: usize) -> usize {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "pc" => pc,
        _ => usable,
    }
}

fn schedule(enabled: bool, processors: usize, avrt: Option<&'static Avrt>) -> Option<Membership> {
    if !enabled {
        return None;
    }
    if let Some(avrt) = avrt.filter(|_| processors > 12) {
        let mut task = 0;
        let member = unsafe { (avrt.join)(windows_sys::core::w!("Games"), &mut task) };
        if !member.is_null() {
            return Some(Membership(member, avrt));
        }
    }
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    None
}
