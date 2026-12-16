// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicU16, AtomicU64};
use std::sync::{Mutex, MutexGuard, OnceLock};

pub(in crate::host) const NAMED: u16 = 1 << 0;
pub(in crate::host) const ENTRIES: u16 = 1 << 1;
pub(in crate::host) const STARTS: u16 = 1 << 2;
pub(in crate::host) const AWAY: u16 = 1 << 3;
pub(in crate::host) const TWINS: u16 = 1 << 4;
pub(in crate::host) const PIPELINES: u16 = 1 << 5;
pub(in crate::host) const CARD_READS: u16 = 1 << 6;
pub(in crate::host) const COPIED_INTO: u16 = 1 << 7;
pub(in crate::host) const STRUCTURES: u16 = 1 << 8;
pub(in crate::host) const CARD_CONSTANTS: u16 = 1 << 9;
pub(in crate::host) const NOTES: u16 = 1 << 10;
pub(in crate::host) const SCRATCH: u16 = 1 << 11;
pub(in crate::host) const ALL: u16 = (1 << 12) - 1;

#[inline]
pub(in crate::host) fn mark(mask: &AtomicU16, bits: u16) {
    if mask.load(Relaxed) & bits != bits {
        mask.fetch_or(bits, Relaxed);
    }
}

pub(in crate::host) fn to_empty(touched: u16, lean: bool) -> u16 {
    if lean { touched } else { ALL }
}

pub(in crate::host) fn lock<T>(field: &Mutex<T>) -> MutexGuard<'_, T> {
    field.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::host) struct Lean {
    pub(in crate::host) mask: bool,
    pub(in crate::host) priority: bool,
}

fn lean_of(value: Option<&str>) -> Lean {
    let (mask, priority) = match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0") => (false, false),
        Some("mask") => (true, false),
        Some("priority") => (false, true),
        _ => (true, true),
    };
    Lean { mask, priority }
}

pub(in crate::host) fn lean() -> Lean {
    static LEAN: OnceLock<Lean> = OnceLock::new();
    *LEAN.get_or_init(|| {
        let lean = lean_of(std::env::var("KELVAROQ_LAND_LEAN").ok().as_deref());
        tracing::info!(
            target: "kelvaroq_gpu::host",
            mask = lean.mask,
            priority = lean.priority,
            "list recycling: a host list's reset empties only the fields its recording touched \
             (mask), and the thread that recycles landed lists runs above normal priority outside \
             the multimedia scheduler (priority) (KELVAROQ_LAND_LEAN unset or =1 both, =mask, \
             =priority, =0 neither: every field emptied, the recycler scheduled as the other queue \
             workers)"
        );
        lean
    })
}

static RESETS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

pub(in crate::host) fn count(recycled: bool, touched: u16, emptied: u16) {
    let at = if recycled { 0 } else { 3 };
    let counts = &RESETS[at..at + 3];
    counts[0].fetch_add(1, Relaxed);
    counts[1].fetch_add(emptied.count_ones().into(), Relaxed);
    counts[2].fetch_add(touched.count_ones().into(), Relaxed);
}

pub(crate) fn minute_line(frames: f64) {
    let r = RESETS.each_ref().map(|c| c.swap(0, Relaxed));
    let each = |of: u64, n: u64| if n > 0 { of as f64 / n as f64 } else { 0.0 };
    let per_frame = r[0] as f64 / frames.max(1.0);
    let lean = lean();
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "list resets in the minute: {} recycled after their flight landed ({per_frame:.1} a frame), \
         {:.2} of {} fields emptied each ({:.2} touched by their recording); {} reset by the \
         title, {:.2} emptied each ({:.2} touched); KELVAROQ_LAND_LEAN mask {}, priority {}",
        r[0],
        each(r[1], r[0]),
        ALL.count_ones(),
        each(r[2], r[0]),
        r[3],
        each(r[4], r[3]),
        each(r[5], r[3]),
        if lean.mask { "on" } else { "off" },
        if lean.priority { "on" } else { "off" },
    );
}
