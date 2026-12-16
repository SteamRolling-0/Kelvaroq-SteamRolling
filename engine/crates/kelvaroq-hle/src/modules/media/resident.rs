// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

pub const PAGE: usize = 4096;
const CAP_LEAST: usize = 64 << 20;
const CAP_MOST: usize = 1 << 30;
const QUOTA_STEP: usize = 64 << 20;
const SAMPLES_MOST: usize = 16_384;
const SLEEP_LOST_MS: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Heap,
    Opus,
    Dsp,
}

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_on(std::env::var("KELVAROQ_AUDIO_RESIDENT").ok().as_deref());
        tracing::info!(
            on,
            cap_mb = cap() >> 20,
            "audio memory: the title's sound kept in the working set, the APU heap, the Opus blocks and the DSP base \
             (KELVAROQ_AUDIO_RESIDENT)"
        );
        on
    })
}

pub fn switch_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub fn cap_for(physical: u64) -> usize {
    usize::try_from(physical / 32)
        .unwrap_or(usize::MAX)
        .clamp(CAP_LEAST, CAP_MOST)
}

pub fn whole_pages(at: usize, len: usize) -> Option<(usize, usize)> {
    let start = at.checked_next_multiple_of(PAGE)?;
    let end = at.checked_add(len)? & !(PAGE - 1);
    (end > start).then(|| (start, end - start))
}

pub fn sample_pages(ranges: &[(usize, usize)], most: usize) -> Vec<usize> {
    let pages: usize = ranges.iter().map(|&(_, len)| len / PAGE).sum();
    let stride = pages.div_ceil(most.max(1)).max(1);
    let mut out = Vec::with_capacity(pages / stride + ranges.len());
    for &(start, len) in ranges {
        out.extend((0..len / PAGE).step_by(stride).map(|i| start + i * PAGE));
    }
    out
}

struct Entry {
    len: usize,
    kind: Kind,
    locked: Option<(usize, usize)>,
}

struct Registry {
    blocks: BTreeMap<usize, Entry>,
    locked: usize,
    quota_added: usize,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    blocks: BTreeMap::new(),
    locked: 0,
    quota_added: 0,
});

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

static REFUSED: AtomicU64 = AtomicU64::new(0);
static LOCK_NANOS: AtomicU64 = AtomicU64::new(0);
static LOCK_WORST_NANOS: AtomicU64 = AtomicU64::new(0);
static TIMER_ASKED: AtomicU64 = AtomicU64::new(0);
static FAULTS_BEFORE: AtomicU64 = AtomicU64::new(u64::MAX);
static PHYSICAL: AtomicUsize = AtomicUsize::new(0);

fn cap() -> usize {
    let mut physical = PHYSICAL.load(Relaxed);
    if physical == 0 {
        physical = host::physical_bytes().unwrap_or(16 << 30);
        PHYSICAL.store(physical, Relaxed);
    }
    cap_for(physical as u64)
}

pub fn track(at: *const u8, len: usize, kind: Kind) {
    let at = at as usize;
    if at == 0 || len == 0 {
        return;
    }
    let pages = if on() && kind != Kind::Dsp {
        whole_pages(at, len)
    } else {
        None
    };
    let mut raise = 0;
    let promised = {
        let mut r = registry();
        r.blocks.insert(
            at,
            Entry {
                len,
                kind,
                locked: None,
            },
        );
        match pages {
            Some((_, bytes)) if r.locked + bytes <= cap() => {
                r.locked += bytes;
                let need = r.locked + QUOTA_STEP / 4;
                if need > r.quota_added {
                    raise = (need - r.quota_added).max(QUOTA_STEP);
                    r.quota_added += raise;
                }
                pages
            }
            Some(_) => {
                if REFUSED.fetch_add(1, Relaxed) == 0 {
                    tracing::info!(
                        cap_mb = cap() >> 20,
                        "audio memory: the cap is reached; later blocks are not locked"
                    );
                }
                None
            }
            None => None,
        }
    };
    let Some((start, bytes)) = promised else {
        return;
    };
    let begun = Instant::now();
    if raise > 0 {
        host::raise_minimum(raise);
    }
    let locked = host::lock(start, bytes);
    let nanos = begun.elapsed().as_nanos() as u64;
    LOCK_NANOS.fetch_add(nanos, Relaxed);
    LOCK_WORST_NANOS.fetch_max(nanos, Relaxed);
    let mut r = registry();
    match r.blocks.get_mut(&at) {
        Some(e) if locked => e.locked = Some((start, bytes)),
        _ => {
            r.locked -= bytes;
            if locked {
                drop(r);
                host::unlock(start, bytes);
            } else if REFUSED.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(
                    bytes,
                    "audio memory: Windows refused to keep a block in the working set"
                );
            }
        }
    }
}

pub fn untrack(at: *const u8) {
    let entry = registry().blocks.remove(&(at as usize));
    let Some(Entry {
        locked: Some((start, bytes)),
        ..
    }) = entry
    else {
        return;
    };
    host::unlock(start, bytes);
    registry().locked -= bytes;
}

fn snapshot() -> ([usize; 3], usize, [Vec<(usize, usize)>; 3]) {
    let r = registry();
    let mut by_kind = [0usize; 3];
    let mut ranges: [Vec<(usize, usize)>; 3] = Default::default();
    for (&at, e) in &r.blocks {
        by_kind[e.kind as usize] += e.len;
        ranges[e.kind as usize].extend(whole_pages(at, e.len));
    }
    (by_kind, r.locked, ranges)
}

fn resident_words(ranges: &[Vec<(usize, usize)>; 3]) -> String {
    let mut looked = 0u64;
    let mut parts = Vec::with_capacity(3);
    for (name, kind) in [
        ("APU heap", Kind::Heap),
        ("Opus", Kind::Opus),
        ("DSP", Kind::Dsp),
    ] {
        let pages = sample_pages(&ranges[kind as usize], SAMPLES_MOST / 3);
        let share = match host::resident(&pages) {
            Some((n, of)) if of > 0 => {
                looked += of;
                format!("{:.1}%", n as f64 * 100.0 / of as f64)
            }
            _ if pages.is_empty() => "none".into(),
            _ => "unknown".into(),
        };
        parts.push(format!("{name} {share}"));
    }
    format!("{} ({looked} pages looked at)", parts.join(", "))
}

pub fn timer_check() -> f64 {
    let ms = (0..3).map(|_| host::sleep_1ms()).fold(f64::MAX, f64::min);
    if ms >= SLEEP_LOST_MS && timer_guard_on() {
        if TIMER_ASKED.fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                ms,
                "audio: a 1 ms sleep takes {ms:.1} ms, the 1 ms timer is gone; asked again"
            );
        }
        crate::runtime::use_console_timers();
    }
    ms
}

fn timer_guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("KELVAROQ_TIMER_GUARD").ok().as_deref()))
}

pub fn words() -> String {
    let (by_kind, locked, ranges) = snapshot();
    let registered: usize = by_kind.iter().sum();
    let resident = resident_words(&ranges);
    let (working_set, faults) = host::process_memory().unwrap_or((0, 0));
    let before = FAULTS_BEFORE.swap(faults, Relaxed);
    let faults_since = if before == u64::MAX {
        None
    } else {
        Some(faults.saturating_sub(before))
    };
    let sleep_ms = timer_check();
    let mb = |b: usize| b >> 20;
    format!(
        "{} MB registered (APU heap {}, Opus {}, DSP {}), {} MB held in the working set (cap {} MB, {}, refused {}, \
         locking {:.1} ms, the longest {:.1}), resident now {}; the process: working set {} MB, page faults {}; a 1 ms \
         sleep takes {:.1} ms (the timer asked again {})",
        mb(registered),
        mb(by_kind[Kind::Heap as usize]),
        mb(by_kind[Kind::Opus as usize]),
        mb(by_kind[Kind::Dsp as usize]),
        mb(locked),
        mb(cap()),
        if on() {
            "KELVAROQ_AUDIO_RESIDENT on"
        } else {
            "off"
        },
        REFUSED.load(Relaxed),
        LOCK_NANOS.swap(0, Relaxed) as f64 / 1e6,
        LOCK_WORST_NANOS.swap(0, Relaxed) as f64 / 1e6,
        resident,
        working_set >> 20,
        faults_since.map_or_else(
            || "(first line)".into(),
            |n| format!("{n} since the last line")
        ),
        sleep_ms,
        TIMER_ASKED.load(Relaxed),
    )
}

mod host {
    use super::PAGE;
    use windows_sys::Win32::System::Memory::{
        GetProcessWorkingSetSizeEx, SetProcessWorkingSetSizeEx, VirtualLock, VirtualUnlock,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetPerformanceInfo, K32GetProcessMemoryInfo, K32QueryWorkingSetEx,
        PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS, PSAPI_WORKING_SET_EX_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, Sleep};

    pub fn physical_bytes() -> Option<usize> {
        let mut p = PERFORMANCE_INFORMATION {
            cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        (unsafe { K32GetPerformanceInfo(&mut p, p.cb) } != 0)
            .then(|| p.PhysicalTotal.saturating_mul(p.PageSize))
    }

    pub fn raise_minimum(bytes: usize) {
        let (mut min, mut max, mut flags) = (0usize, 0usize, 0u32);
        if unsafe {
            GetProcessWorkingSetSizeEx(GetCurrentProcess(), &mut min, &mut max, &mut flags)
        } == 0
        {
            return;
        }
        let min = min.saturating_add(bytes);
        let max = max.max(min.saturating_add(16 * PAGE));
        if unsafe { SetProcessWorkingSetSizeEx(GetCurrentProcess(), min, max, flags) } == 0 {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!(
                    min_mb = min >> 20,
                    error = ?std::io::Error::last_os_error(),
                    "audio memory: the minimum working set could not be raised"
                );
            }
        }
    }

    pub fn lock(at: usize, len: usize) -> bool {
        unsafe { VirtualLock(at as *const _, len) != 0 }
    }

    pub fn unlock(at: usize, len: usize) {
        unsafe { VirtualUnlock(at as *const _, len) };
    }

    pub fn resident(pages: &[usize]) -> Option<(u64, u64)> {
        if pages.is_empty() {
            return None;
        }
        let mut info: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = pages
            .iter()
            .map(|&p| PSAPI_WORKING_SET_EX_INFORMATION {
                VirtualAddress: p as *mut _,
                ..Default::default()
            })
            .collect();
        let bytes = u32::try_from(size_of_val(info.as_slice())).ok()?;
        if unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), info.as_mut_ptr().cast(), bytes) }
            == 0
        {
            return None;
        }
        let valid = info
            .iter()
            .filter(|i| unsafe { i.VirtualAttributes.Flags } & 1 == 1)
            .count();
        Some((valid as u64, info.len() as u64))
    }

    pub fn process_memory() -> Option<(usize, u64)> {
        let mut c = PROCESS_MEMORY_COUNTERS {
            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0)
            .then(|| (c.WorkingSetSize, u64::from(c.PageFaultCount)))
    }

    pub fn sleep_1ms() -> f64 {
        let at = std::time::Instant::now();
        unsafe { Sleep(1) };
        at.elapsed().as_secs_f64() * 1000.0
    }
}
