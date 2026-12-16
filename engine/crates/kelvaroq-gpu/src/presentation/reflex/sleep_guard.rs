// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

pub(super) const LONG_US: u64 = 250_000;
pub(super) const LIMIT: u32 = 3;

static RUN: AtomicU32 = AtomicU32::new(0);
static TRIPPED: AtomicBool = AtomicBool::new(false);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_by(std::env::var("KELVAROQ_TICK_SLEEP_GUARD").ok().as_deref()))
}

pub(super) fn on_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) fn step(run: u32, slept_us: u64) -> (u32, bool) {
    if slept_us > LONG_US {
        let run = run.saturating_add(1);
        (run, run >= LIMIT)
    } else {
        (0, false)
    }
}

pub(super) fn note(slept_us: u64) -> bool {
    if !on() || TRIPPED.load(Relaxed) {
        return false;
    }
    let (run, trip) = step(RUN.load(Relaxed), slept_us);
    RUN.store(run, Relaxed);
    trip && !TRIPPED.swap(true, Relaxed)
}

pub(super) fn tripped() -> bool {
    TRIPPED.load(Relaxed)
}
