// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, EXCEPTION_SINGLE_STEP, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, CONTEXT_DEBUG_REGISTERS_AMD64, EXCEPTION_POINTERS, GetThreadContext,
    SetThreadContext,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
    THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
};

use crate::crash::AlignedContext;

pub const SLOTS: usize = 64;

const DR7_WATCH: u64 = 0b01_0101 | (0xBBB << 16);
const DR7_FIELDS_0_2: u64 = 0b11_1111 | (0xfff << 16);
const DR6_BS: u64 = 1 << 14;
const DEBUG_REGS_FLAG: u32 = 0x10;

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const EXCEPTION_CONTINUE_EXECUTION: i32 = -1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub word: usize,
    pub after: usize,
    pub count: u32,
    pub thread: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disarmed {
    pub threads: usize,
    pub hits: Vec<Hit>,
    pub lost: u64,
}

struct Table {
    keys: [AtomicU64; SLOTS],
    counts: [AtomicU32; SLOTS],
    threads: [AtomicU32; SLOTS],
    lost: AtomicU64,
}

impl Table {
    const fn new() -> Table {
        Table {
            keys: [const { AtomicU64::new(0) }; SLOTS],
            counts: [const { AtomicU32::new(0) }; SLOTS],
            threads: [const { AtomicU32::new(0) }; SLOTS],
            lost: AtomicU64::new(0),
        }
    }

    fn key(word: usize, after: usize) -> u64 {
        (after as u64 & 0x00FF_FFFF_FFFF_FFFF) | ((word as u64 + 1) << 56)
    }

    fn record(&self, word: usize, after: usize, thread: u32) {
        let key = Table::key(word, after);
        let start = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58) as usize % SLOTS;
        for i in 0..SLOTS {
            let at = (start + i) % SLOTS;
            match self.keys[at].compare_exchange(0, key, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => {}
                Err(found) if found == key => {}
                Err(_) => continue,
            }
            self.counts[at].fetch_add(1, Ordering::Relaxed);
            self.threads[at].store(thread, Ordering::Relaxed);
            return;
        }
        self.lost.fetch_add(1, Ordering::Relaxed);
    }

    fn take(&self) -> (Vec<Hit>, u64) {
        let mut hits = Vec::new();
        for at in 0..SLOTS {
            let key = self.keys[at].swap(0, Ordering::AcqRel);
            let count = self.counts[at].swap(0, Ordering::AcqRel);
            let thread = self.threads[at].swap(0, Ordering::AcqRel);
            if key != 0 {
                let (word, after) = ((key >> 56) as usize - 1, (key & 0x00FF_FFFF_FFFF_FFFF) as usize);
                hits.push(Hit { word, after, count, thread });
            }
        }
        hits.sort_by(|a, b| b.count.cmp(&a.count).then(a.after.cmp(&b.after)));
        (hits, self.lost.swap(0, Ordering::AcqRel))
    }
}

static TABLE: Table = Table::new();
static TARGETS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static ARMED: AtomicBool = AtomicBool::new(false);
static HANDLER: AtomicBool = AtomicBool::new(false);
static SAVED: Mutex<Vec<(u32, [u64; 5])>> = Mutex::new(Vec::new());

fn dr7_with_watch(dr7: u64) -> u64 {
    (dr7 & !DR7_FIELDS_0_2) | DR7_WATCH
}

fn threads() -> Vec<u32> {
    let (process, snapshot) = unsafe { (GetCurrentProcessId(), CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)) };
    let mut ids = Vec::new();
    if snapshot == INVALID_HANDLE_VALUE {
        return ids;
    }
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    let mut more = unsafe { Thread32First(snapshot, &mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == process {
            ids.push(entry.th32ThreadID);
        }
        more = unsafe { Thread32Next(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    ids
}

fn with_registers(id: u32, change: impl Fn(&mut [u64; 5])) -> Option<[u64; 5]> {
    let mut context = AlignedContext(unsafe { std::mem::zeroed() });
    let c = &mut context.0;
    let own = id == unsafe { GetCurrentThreadId() };
    let thread = if own {
        unsafe { GetCurrentThread() }
    } else {
        let handle = unsafe { OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, id) };
        if handle.is_null() {
            return None;
        }
        if unsafe { SuspendThread(handle) } == u32::MAX {
            unsafe { CloseHandle(handle) };
            return None;
        }
        handle
    };
    c.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
    let before = (unsafe { GetThreadContext(thread, &mut *c) } != 0).then_some([c.Dr0, c.Dr1, c.Dr2, c.Dr3, c.Dr7]);
    let set = before.is_some_and(|before| {
        let mut regs = before;
        change(&mut regs);
        [c.Dr0, c.Dr1, c.Dr2, c.Dr3, c.Dr7] = regs;
        c.Dr6 = 0;
        c.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
        unsafe { SetThreadContext(thread, &*c) != 0 }
    });
    if !own {
        unsafe {
            ResumeThread(thread);
            CloseHandle(thread);
        }
    }
    if set { before } else { None }
}

pub fn arm(targets: [u64; 3]) -> usize {
    if targets.iter().all(|&t| t == 0 || !t.is_multiple_of(8)) || ARMED.swap(true, Ordering::AcqRel) {
        return 0;
    }
    let targets = targets.map(|t| if t.is_multiple_of(8) { t } else { 0 });
    for (slot, target) in TARGETS.iter().zip(targets) {
        slot.store(target, Ordering::Release);
    }
    let _ = TABLE.take();
    if !HANDLER.swap(true, Ordering::AcqRel) {
        unsafe { AddVectoredExceptionHandler(1, Some(watch_hit)) };
    }
    let ids = threads();
    let mut saved = Vec::with_capacity(ids.len());
    for id in ids {
        let armed = with_registers(id, |r| {
            [r[0], r[1], r[2]] = targets;
            r[4] = dr7_with_watch(r[4]);
        });
        if let Some(before) = armed {
            saved.push((id, before));
        }
    }
    let n = saved.len();
    *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = saved;
    n
}

pub fn disarm() -> Disarmed {
    let saved = std::mem::take(&mut *SAVED.lock().unwrap_or_else(|e| e.into_inner()));
    let threads = saved.len();
    for (id, before) in saved {
        let _ = with_registers(id, |r| *r = before);
    }
    ARMED.store(false, Ordering::Release);
    let (hits, lost) = TABLE.take();
    for slot in &TARGETS {
        slot.store(0, Ordering::Release);
    }
    Disarmed { threads, hits, lost }
}

unsafe extern "system" fn watch_hit(info: *mut EXCEPTION_POINTERS) -> i32 {
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    if record.ExceptionCode != EXCEPTION_SINGLE_STEP || !ARMED.load(Ordering::Acquire) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    if context.ContextFlags & DEBUG_REGS_FLAG == 0 {
        let mut own = AlignedContext(unsafe { std::mem::zeroed() });
        own.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
        if unsafe { GetThreadContext(GetCurrentThread(), &mut own.0) } == 0 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let r = &own.0;
        (context.Dr0, context.Dr1, context.Dr2, context.Dr3) = (r.Dr0, r.Dr1, r.Dr2, r.Dr3);
        (context.Dr6, context.Dr7) = (r.Dr6, r.Dr7);
        context.ContextFlags |= CONTEXT_DEBUG_REGISTERS_AMD64;
    }
    let registers = [context.Dr0, context.Dr1, context.Dr2];
    let thread = unsafe { GetCurrentThreadId() };
    let mut ours = 0;
    for (word, target) in TARGETS.iter().enumerate() {
        let target = target.load(Ordering::Acquire);
        if target == 0 || context.Dr6 & (1 << word) == 0 || registers[word] != target {
            continue;
        }
        ours |= 1 << word;
        TABLE.record(word, context.Rip as usize, thread);
    }
    if ours == 0 {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    context.Dr6 &= !ours;
    if context.Dr6 & DR6_BS != 0 {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    EXCEPTION_CONTINUE_EXECUTION
}
