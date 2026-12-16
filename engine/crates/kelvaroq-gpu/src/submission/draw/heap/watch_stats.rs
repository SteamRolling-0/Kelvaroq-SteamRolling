// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

fn requested(index: bool, value: Option<&std::ffi::OsStr>) -> bool {
    index || super::watch::requested(value)
}

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        requested(
            super::heap_watch_index(),
            std::env::var_os("KELVAROQ_HEAP_WATCH_STATS").as_deref(),
        )
    })
}

#[derive(Default)]
pub(super) struct Upkeep {
    pub(super) edits: u64,
    pub(super) ns: u64,
    pub(super) peak_refs: usize,
    pub(super) peak_bytes: usize,
    pub(super) failed: bool,
}

#[derive(Default)]
pub(super) struct Search {
    pub(super) changes: usize,
    pub(super) distinct: usize,
    pub(super) candidates: usize,
    pub(super) slots: usize,
    pub(super) ns: u64,
    pub(super) indexed: bool,
}

#[derive(Default)]
struct Window {
    passes: u64,
    all: u64,
    searches: u64,
    indexed: u64,
    changes: usize,
    distinct: usize,
    searchable: usize,
    candidates: usize,
    hits: usize,
    final_slots: usize,
    search_ns: u64,
    upkeep: Upkeep,
    failures: u64,
    lock_wait: Duration,
    held: Duration,
    elapsed: Duration,
    waits: u64,
    waited: Duration,
}

#[derive(Default)]
struct Meter {
    total: Window,
    parts: [Option<(i64, Window)>; 4],
    overflow: bool,
}

static WINDOW: Mutex<Option<Meter>> = Mutex::new(None);

fn record(add: impl Fn(&mut Window)) {
    let second = crate::overlay::bench::flight_second();
    let mut guard = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let meter = guard.get_or_insert_with(Meter::default);
    add(&mut meter.total);
    if let Some(second) = second {
        for part in &mut meter.parts {
            let (at, window) = part.get_or_insert_with(|| (second, Window::default()));
            if *at == second {
                add(window);
                return;
            }
        }
        meter.overflow = true;
    }
}

pub(super) fn waited(time: Duration) {
    if !enabled() {
        return;
    }
    record(|w| {
        w.waits += 1;
        w.waited += time;
    });
}

pub(super) fn pass(
    search: Search,
    upkeep: Upkeep,
    all: bool,
    slots: usize,
    lock_wait: Duration,
    held: Duration,
    elapsed: Duration,
) {
    record(|w| {
        w.passes += 1;
        w.all += u64::from(all);
        w.searches += u64::from(search.changes != 0);
        w.indexed += u64::from(search.indexed);
        w.changes += search.changes;
        w.distinct += search.distinct;
        if search.changes != 0 {
            w.searchable += search.distinct;
        }
        w.candidates += search.candidates;
        w.hits += search.slots;
        w.final_slots += slots;
        w.search_ns += search.ns;
        w.upkeep.edits += upkeep.edits;
        w.upkeep.ns += upkeep.ns;
        w.upkeep.peak_refs = w.upkeep.peak_refs.max(upkeep.peak_refs);
        w.upkeep.peak_bytes = w.upkeep.peak_bytes.max(upkeep.peak_bytes);
        w.failures += u64::from(upkeep.failed);
        w.lock_wait += lock_wait;
        w.held += held;
        w.elapsed += elapsed;
    });
}

pub(super) fn line(frames: f64) {
    if !enabled() {
        return;
    }
    let Some(meter) = WINDOW.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    log(meter.total, frames, -1, meter.overflow);
    for (second, part) in meter.parts.into_iter().flatten() {
        log(part, 0.0, second, meter.overflow);
    }
}

fn log(w: Window, frames: f64, flight_s: i64, overflow: bool) {
    tracing::info!(
        frames,
        flight_s,
        overflow,
        passes = w.passes,
        all = w.all,
        searches = w.searches,
        indexed = w.indexed,
        joined = w.changes,
        distinct = w.distinct,
        searchable = w.searchable,
        candidates = w.candidates,
        hits = w.hits,
        slots = w.final_slots,
        search_ns = w.search_ns,
        edits = w.upkeep.edits,
        upkeep_ns = w.upkeep.ns,
        peak_refs = w.upkeep.peak_refs,
        peak_bytes = w.upkeep.peak_bytes,
        failures = w.failures,
        lock_wait_ns = w.lock_wait.as_nanos() as u64,
        held_ns = w.held.as_nanos() as u64,
        pass_ns = w.elapsed.as_nanos() as u64,
        waits = w.waits,
        waited_ns = w.waited.as_nanos() as u64,
        "heap watch"
    );
}

#[test]
fn watch_meter_is_opt_in_for_the_reference_scan() {
    use std::ffi::OsStr;

    assert!(!requested(false, None));
    for value in ["0", "", "true", " 1"] {
        assert!(!requested(false, Some(OsStr::new(value))));
    }
    assert!(requested(false, Some(OsStr::new("1"))));
    assert!(requested(true, None));
}
