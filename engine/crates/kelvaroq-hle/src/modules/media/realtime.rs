// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{OsString, c_void};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;

pub fn switch_on(value: Option<OsString>) -> bool {
    value.is_none_or(|v| v != "0")
}

pub const TIME_CRITICAL: i32 = 15;
const ABOVE_NORMAL: i32 = 1;

pub fn decoder_priority(realtime: bool, asked: Option<&str>) -> i32 {
    match asked.and_then(|v| v.trim().parse::<i32>().ok()) {
        Some(p) => p.clamp(-2, 2),
        None if realtime => TIME_CRITICAL,
        None => ABOVE_NORMAL,
    }
}

pub type JoinFn = unsafe extern "system" fn(*const u16, *mut u32) -> *mut c_void;
pub type LeaveFn = unsafe extern "system" fn(*mut c_void) -> i32;
pub type RankFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;

pub const TASK: &str = "Pro Audio";

pub enum Joined {
    Member(Membership),
    Missing,
    Refused(Option<i32>),
}

pub struct Membership {
    handle: *mut c_void,
    leave: LeaveFn,
}

impl Membership {
    pub fn set_rank(&self, set: RankFn, rank: i32) -> bool {
        unsafe { set(self.handle, rank) != 0 }
    }
}

impl Drop for Membership {
    fn drop(&mut self) {
        unsafe { (self.leave)(self.handle) };
    }
}

pub fn join(entry: Option<(JoinFn, LeaveFn)>, task: &str) -> Joined {
    let Some((join, leave)) = entry else {
        return Joined::Missing;
    };
    let name: Vec<u16> = task.encode_utf16().chain([0]).collect();
    let mut index = 0u32;
    let handle = unsafe { join(name.as_ptr(), &mut index) };
    if handle.is_null() {
        Joined::Refused(std::io::Error::last_os_error().raw_os_error())
    } else {
        Joined::Member(Membership { handle, leave })
    }
}

#[derive(Default)]
pub struct FillClock(AtomicU64);

impl FillClock {
    pub const fn new() -> FillClock {
        FillClock(AtomicU64::new(0))
    }

    pub fn tick(&self, now: u64) -> Option<u64> {
        let last = self.0.swap(now, Relaxed);
        (last != 0).then(|| now.saturating_sub(last))
    }

    pub fn forget(&self) {
        self.0.store(0, Relaxed);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub missed: u64,
    pub late: bool,
}

pub fn judge(gap: u64, period: u64) -> Gap {
    if period == 0 {
        return Gap { missed: 0, late: false };
    }
    Gap {
        missed: (gap / period).saturating_sub(1),
        late: gap.saturating_mul(2) > period.saturating_mul(3),
    }
}

#[derive(Default)]
pub struct FillGaps {
    fills: AtomicU64,
    underruns: AtomicU64,
    late: AtomicU64,
    worst: AtomicU64,
    period: AtomicU64,
}

impl FillGaps {
    pub const fn new() -> FillGaps {
        FillGaps {
            fills: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            late: AtomicU64::new(0),
            worst: AtomicU64::new(0),
            period: AtomicU64::new(0),
        }
    }

    pub fn fill(&self, gap: Option<u64>, period: u64) {
        self.fills.fetch_add(1, Relaxed);
        self.period.store(period, Relaxed);
        let Some(gap) = gap else { return };
        self.worst.fetch_max(gap, Relaxed);
        let gap = judge(gap, period);
        self.underruns.fetch_add(gap.missed, Relaxed);
        if gap.late {
            self.late.fetch_add(1, Relaxed);
        }
    }

    pub fn take(&self) -> FillStats {
        FillStats {
            fills: self.fills.swap(0, Relaxed),
            underruns: self.underruns.swap(0, Relaxed),
            late_fills: self.late.swap(0, Relaxed),
            worst_gap_ms: self.worst.swap(0, Relaxed) as f64 / 1e6,
            period_ms: self.period.load(Relaxed) as f64 / 1e6,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FillStats {
    pub fills: u64,
    pub underruns: u64,
    pub late_fills: u64,
    pub worst_gap_ms: f64,
    pub period_ms: f64,
}

pub fn realtime_words(on: bool, joined: u64, refused: u64, missing: bool) -> String {
    if !on {
        return "realtime off".to_owned();
    }
    let threads = |n: u64| format!("{n} thread{}", if n == 1 { "" } else { "s" });
    let mmcss = if missing {
        "mmcss missing".to_owned()
    } else if joined == 0 && refused == 0 {
        "mmcss not asked yet".to_owned()
    } else if refused == 0 {
        format!("mmcss ok, {}", threads(joined))
    } else {
        format!("mmcss refused {refused}, {} in", threads(joined))
    };
    format!("realtime on ({mmcss})")
}

pub fn output_line(s: &FillStats, realtime: &str) -> String {
    format!(
        "underruns {}, late fills {}, worst fill gap {:.1} ms, fills {}, period {:.1} ms, {realtime}",
        s.underruns, s.late_fills, s.worst_gap_ms, s.fills, s.period_ms
    )
}

pub const MIXER_PERIOD_NS: u64 = 5_333_333;
const SAME_TICK_NS: u64 = 1_000_000;
const PAUSE_NS: u64 = 100_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickClock {
    last: u64,
    tick: u64,
}

impl TickClock {
    pub const fn new() -> TickClock {
        TickClock { last: 0, tick: 0 }
    }

    pub fn consume(&mut self, now: u64) -> Option<u64> {
        let starts = self.last == 0 || now.saturating_sub(self.last) > SAME_TICK_NS;
        self.last = now;
        if !starts {
            return None;
        }
        let gap = if self.tick == 0 { 0 } else { now.saturating_sub(self.tick) };
        self.tick = now;
        Some(gap)
    }
}

#[derive(Default)]
pub struct MixerTicks {
    ticks: AtomicU64,
    late: AtomicU64,
    pauses: AtomicU64,
    worst: AtomicU64,
}

impl MixerTicks {
    pub const fn new() -> MixerTicks {
        MixerTicks {
            ticks: AtomicU64::new(0),
            late: AtomicU64::new(0),
            pauses: AtomicU64::new(0),
            worst: AtomicU64::new(0),
        }
    }

    pub fn tick(&self, gap: u64) {
        self.ticks.fetch_add(1, Relaxed);
        if gap > PAUSE_NS {
            self.pauses.fetch_add(1, Relaxed);
            return;
        }
        self.worst.fetch_max(gap, Relaxed);
        if judge(gap, MIXER_PERIOD_NS).late {
            self.late.fetch_add(1, Relaxed);
        }
    }

    pub fn take(&self) -> MixerStats {
        MixerStats {
            ticks: self.ticks.swap(0, Relaxed),
            late: self.late.swap(0, Relaxed),
            pauses: self.pauses.swap(0, Relaxed),
            worst_gap_ms: self.worst.swap(0, Relaxed) as f64 / 1e6,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MixerStats {
    pub ticks: u64,
    pub late: u64,
    pub pauses: u64,
    pub worst_gap_ms: f64,
}

pub fn mixer_words(s: &MixerStats, in_mmcss: u64) -> String {
    format!(
        "mixer: ticks {}, late ticks {}, worst tick gap {:.1} ms, pauses {}, in mmcss {in_mmcss}",
        s.ticks, s.late, s.worst_gap_ms, s.pauses
    )
}

pub fn now_ns() -> u64 {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    ORIGIN.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64 + 1
}

pub const MOST_MIXER_THREADS: u64 = 2;

pub fn mixer_may_join(realtime: bool, switch: bool, priority: i32, already_in: bool) -> bool {
    realtime && switch && priority >= TIME_CRITICAL && !already_in
}

pub fn claim(taken: &AtomicU64, most: u64) -> bool {
    taken.fetch_update(Relaxed, Relaxed, |n| (n < most).then_some(n + 1)).is_ok()
}
