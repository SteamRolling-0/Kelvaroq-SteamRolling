// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::fmt::Write as _;

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationThread, ThreadBasicInformation, ThreadQuerySetWin32StartAddress,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_CONTROL_AMD64, CONTEXT_FULL_AMD64, GetThreadContext,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, GetThreadDescription, OpenThread, ResumeThread,
    SuspendThread, THREAD_GET_CONTEXT, THREAD_QUERY_INFORMATION, THREAD_SUSPEND_RESUME,
};

use crate::crash::{MAX_FRAMES, locate, walk_stack_into};

pub fn dump_stacks_on_schedule() {
    let Ok(list) = std::env::var("KELVAROQ_STACKS") else {
        return;
    };
    let mut times: Vec<f64> = list
        .split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect();
    times.sort_by(f64::total_cmp);
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        for t in times {
            let at = std::time::Duration::from_secs_f64(t.max(0.0));
            std::thread::sleep(at.saturating_sub(start.elapsed()));
            dump_stacks();
        }
    });
}

#[repr(C)]
struct ThreadBasics {
    exit_status: i32,
    teb: *const usize,
    client_id: [usize; 2],
    affinity: usize,
    priority: i32,
    base_priority: i32,
}

#[repr(C, align(16))]
struct Context16(CONTEXT);

fn dump_stacks() {
    let ids = other_threads();
    eprintln!("Kelvaroq: stacks of {} threads", ids.len());
    for id in ids {
        each_stack(id, |line| eprintln!("{line}"), MAX_FRAMES);
    }
}

pub fn stacks_report() -> String {
    let mut text = String::new();
    let samples = sample_count(std::env::var("KELVAROQ_STALL_SAMPLES").ok().as_deref());
    if samples != 0 {
        running_text(&mut text, samples);
    }
    stacks_text(&mut text, MAX_FRAMES);
    text
}

fn sample_count(value: Option<&str>) -> usize {
    value
        .map_or(Some(32), |v| v.trim().parse().ok())
        .unwrap_or(32)
        .min(SAMPLES_MOST)
}

const SAMPLES_MOST: usize = 256;

const SAMPLE_GAP: std::time::Duration = std::time::Duration::from_millis(2);

const TIGHT_BYTES: u64 = 0x100;

const RUNNING_MOST: usize = 16;

fn ran(cycles: u64, window: std::time::Duration) -> bool {
    cycles >= (window.as_micros() as u64).saturating_mul(250)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spin {
    lo: u64,
    hi: u64,
    distinct: usize,
}

impl Spin {
    fn of(rips: &[u64]) -> Option<Spin> {
        let mut seen = rips.to_vec();
        seen.sort_unstable();
        seen.dedup();
        Some(Spin {
            lo: *seen.first()?,
            hi: *seen.last()?,
            distinct: seen.len(),
        })
    }

    fn tight(&self) -> bool {
        self.hi - self.lo <= TIGHT_BYTES
    }
}

fn running_text(out: &mut String, samples: usize) {
    let threads: Vec<(u32, HANDLE)> = other_threads()
        .into_iter()
        .filter_map(|id| {
            let handle = unsafe {
                OpenThread(
                    THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
                    0,
                    id,
                )
            };
            (!handle.is_null()).then_some((id, handle))
        })
        .collect();
    let handles: Vec<HANDLE> = threads.iter().map(|&(_, h)| h).collect();
    let (taken, window) = sample_threads(&handles, samples, SAMPLE_GAP);
    let mut running: Vec<(Spin, usize, u64)> = taken
        .iter()
        .enumerate()
        .filter(|(_, (_, cycles))| ran(*cycles, window))
        .filter_map(|(i, (rips, cycles))| Some((Spin::of(rips)?, i, *cycles)))
        .collect();
    running.sort_by_key(|&(spin, _, cycles)| (!spin.tight(), std::cmp::Reverse(cycles)));
    let (gap, ms) = (SAMPLE_GAP.as_millis(), window.as_millis());
    if running.is_empty() {
        let _ = writeln!(
            out,
            "  no thread ran through {samples} samples of its instruction pointer {gap} ms apart ({ms} ms)"
        );
    } else {
        let _ = writeln!(
            out,
            "  threads that ran through {samples} samples of their instruction pointer {gap} ms apart ({ms} ms; {} of {}):",
            running.len(),
            threads.len()
        );
    }
    for &(spin, i, cycles) in running.iter().take(RUNNING_MOST) {
        let (id, handle) = threads[i];
        let place = match (spin.distinct, spin.tight()) {
            (1, _) => format!("a tight loop at {}", locate(spin.lo as usize)),
            (n, true) => format!(
                "a tight loop in {}..{} ({n} addresses)",
                locate(spin.lo as usize),
                locate(spin.hi as usize)
            ),
            (n, false) => format!(
                "spread over {}..{} ({n} addresses)",
                locate(spin.lo as usize),
                locate(spin.hi as usize)
            ),
        };
        let _ = writeln!(
            out,
            "    thread {id} \"{}\": {place}, {} M cycles",
            read_thread_name(handle),
            cycles / 1_000_000
        );
    }
    for (_, handle) in threads {
        unsafe { CloseHandle(handle) };
    }
}

fn sample_threads(
    threads: &[HANDLE],
    samples: usize,
    gap: std::time::Duration,
) -> (Vec<(Vec<u64>, u64)>, std::time::Duration) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: HANDLE, cycles: *mut u64) -> i32;
    }
    let cycles = |thread: HANDLE| {
        let mut n = 0u64;
        unsafe { QueryThreadCycleTime(thread, &mut n) };
        n
    };
    let began = std::time::Instant::now();
    let before: Vec<u64> = threads.iter().map(|&t| cycles(t)).collect();
    let mut rips: Vec<Vec<u64>> = threads
        .iter()
        .map(|_| Vec::with_capacity(samples))
        .collect();
    let mut context = Context16(unsafe { std::mem::zeroed() });
    for round in 0..samples {
        if round != 0 {
            std::thread::sleep(gap);
        }
        for (&thread, taken) in threads.iter().zip(&mut rips) {
            context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
            unsafe {
                if SuspendThread(thread) == u32::MAX {
                    continue;
                }
                if GetThreadContext(thread, &mut context.0) != 0 {
                    taken.push(context.0.Rip);
                }
                ResumeThread(thread);
            }
        }
    }
    let taken = threads
        .iter()
        .zip(before)
        .zip(rips)
        .map(|((&t, before), rips)| (rips, cycles(t).saturating_sub(before)))
        .collect();
    (taken, began.elapsed())
}

pub(crate) fn stacks_text(out: &mut String, frames: usize) {
    for id in other_threads() {
        each_stack(
            id,
            |line| {
                out.push_str(&line);
                out.push('\n');
            },
            frames,
        );
    }
}

fn each_stack(id: u32, mut line: impl FnMut(String), most: usize) {
    let thread = unsafe {
        OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_QUERY_INFORMATION,
            0,
            id,
        )
    };
    if thread.is_null() {
        return;
    }
    let (frames, (priority, base)) = unwind_thread(thread);
    line(format!(
        "  thread {id} \"{}\" start {} priority {priority} (base {base})",
        read_thread_name(thread),
        locate(query_start_address(thread))
    ));
    for (i, pc) in frames.into_iter().take(most).enumerate() {
        line(format!("    #{i:<2} {}", locate(pc as usize)));
    }
    unsafe { CloseHandle(thread) };
}

fn other_threads() -> Vec<u32> {
    let (process, me) = unsafe { (GetCurrentProcessId(), GetCurrentThreadId()) };
    let mut ids = crate::threads::thread_ids_of(process).unwrap_or_default();
    ids.retain(|&id| id != me);
    ids
}

fn unwind_thread(thread: HANDLE) -> (Vec<u64>, (i32, i32)) {
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    let mut info: ThreadBasics = ThreadBasics {
        exit_status: 0,
        teb: std::ptr::null(),
        client_id: [0; 2],
        affinity: 0,
        priority: 0,
        base_priority: 0,
    };
    let status = unsafe {
        NtQueryInformationThread(
            thread,
            ThreadBasicInformation,
            (&raw mut info).cast(),
            size_of::<ThreadBasics>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status != 0 || info.teb.is_null() {
        return (frames, (0, 0));
    }
    let (high, low) = unsafe { (info.teb.add(1).read(), info.teb.add(2).read()) };
    let mut context = Context16(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_FULL_AMD64;
    unsafe {
        if SuspendThread(thread) == u32::MAX {
            return (frames, (info.priority, info.base_priority));
        }
        if GetThreadContext(thread, &mut context.0) != 0 {
            walk_stack_into(context.0, low, high, &mut frames);
        }
        ResumeThread(thread);
    }
    (frames, (info.priority, info.base_priority))
}

fn query_start_address(thread: HANDLE) -> usize {
    let mut start = 0usize;
    unsafe {
        NtQueryInformationThread(
            thread,
            ThreadQuerySetWin32StartAddress,
            (&raw mut start).cast(),
            size_of::<usize>() as u32,
            std::ptr::null_mut(),
        )
    };
    start
}

pub(crate) fn read_thread_name(thread: HANDLE) -> String {
    let mut name = std::ptr::null_mut();
    unsafe {
        if GetThreadDescription(thread, &mut name) < 0 || name.is_null() {
            return String::new();
        }
        let len = (0..).take_while(|&i| *name.add(i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
        LocalFree(name.cast::<c_void>());
        text
    }
}
