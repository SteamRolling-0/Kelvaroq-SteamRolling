// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::room::{self, Room};

const DEFAULT_MB: u64 = 1024;

fn asked_mb() -> u64 {
    static MB: OnceLock<u64> = OnceLock::new();
    *MB.get_or_init(|| {
        if !super::margin_caps_on() {
            return 0;
        }
        std::env::var("KELVAROQ_COMMIT_RESERVE_MB")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(DEFAULT_MB)
    })
}

pub(super) fn on() -> bool {
    asked_mb() > 0
}

pub(super) fn size_mb(r: &Room, asked_mb: u64) -> u64 {
    let small = (r.total_mb > 0 && r.total_mb <= room::SMALL_PC_MB)
        || (r.job_limit_mb > 0 && r.job_limit_mb <= room::SMALL_JOB_MB);
    if small && r.limit_mb > 0 { asked_mb } else { 0 }
}

pub(super) fn decide(r: &Room, held: bool, size_mb: u64) -> Option<bool> {
    let threshold = room::threshold_mb(r.limit_mb);
    if size_mb == 0 || threshold == 0 {
        return held.then_some(false);
    }
    if held {
        (r.margin_mb < threshold).then_some(false)
    } else {
        (r.margin_mb >= threshold + room::THRESHOLD_HYSTERESIS_MB + size_mb).then_some(true)
    }
}

static HELD: Mutex<Option<(usize, usize)>> = Mutex::new(None);
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(super) fn take(bytes: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualAlloc};
    let high = kelvaroq_core::prefer_high_reserve();
    place(high, |kind| {
        let at = unsafe { VirtualAlloc(std::ptr::null(), bytes, kind, PAGE_READWRITE) };
        (!at.is_null()).then_some(at as usize)
    })
}

const MEM_TOP_DOWN: u32 = 0x0010_0000;

fn place(high: bool, mut allocate: impl FnMut(u32) -> Option<usize>) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE};
    let kind = MEM_COMMIT | MEM_RESERVE;
    if high && let Some(at) = allocate(kind | MEM_TOP_DOWN) {
        return Some(at);
    }
    allocate(kind)
}

pub(super) fn give(at: usize) {
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
    unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) };
}

pub(super) fn look(r: &Room) -> bool {
    let asked = asked_mb();
    if asked == 0 {
        return false;
    }
    let size = size_mb(r, asked);
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    match decide(r, held.is_some(), size) {
        Some(true) => {
            let bytes = (size << 20) as usize;
            match take(bytes) {
                Some(at) => {
                    *held = Some((at, bytes));
                    COUNTS[0].fetch_add(1, Relaxed);
                    tracing::info!(
                        "commit reserve: {size} MB committed, untouched, given back at once under the margin's threshold \
                         of {} MB; margin {} MB (KELVAROQ_COMMIT_RESERVE_MB)",
                        room::threshold_mb(r.limit_mb),
                        r.margin_mb
                    );
                }
                None => {
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!("commit reserve: the system refused {size} MB (KELVAROQ_COMMIT_RESERVE_MB)");
                    });
                }
            }
            false
        }
        Some(false) => {
            let Some((at, bytes)) = held.take() else {
                return false;
            };
            give(at);
            COUNTS[1].fetch_add(1, Relaxed);
            COUNTS[2].store(r.margin_mb, Relaxed);
            tracing::info!(
                "commit reserve: {} MB given back at once, the margin {} MB under its threshold of {} MB, {} of {} MB \
                 committed (KELVAROQ_COMMIT_RESERVE_MB)",
                bytes >> 20,
                r.margin_mb,
                room::threshold_mb(r.limit_mb),
                r.committed_mb,
                r.limit_mb
            );
            true
        }
        None => false,
    }
}

pub(crate) fn said() -> String {
    let asked = asked_mb();
    if asked == 0 {
        return "off (KELVAROQ_COMMIT_RESERVE_MB=0)".to_owned();
    }
    let held = HELD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(0, |&(_, b)| b >> 20);
    let (taken, given, at) = (
        COUNTS[0].load(Relaxed),
        COUNTS[1].load(Relaxed),
        COUNTS[2].load(Relaxed),
    );
    let last = if given > 0 {
        format!(", the last at a margin of {at} MB")
    } else {
        String::new()
    };
    format!("{held} MB held; taken {taken} times, given back {given} times{last}")
}
