// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::compute_queue::work;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    State,
    Barrier,
    Transfer,
    Draw,
}

const CLASSES: usize = 4;

impl Class {
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) work: u8,
    pub(crate) traces: bool,
    pub(crate) ends_at_write: bool,
    pub(crate) pipeline: bool,
}

pub(crate) fn classify(f: Facts) -> Class {
    if f.pipeline || f.work & work::DRAW != 0 {
        Class::Draw
    } else if f.work & (work::COPY | work::OTHER) != 0 || f.traces || f.ends_at_write {
        Class::Transfer
    } else if f.work & work::BARRIER != 0 {
        Class::Barrier
    } else {
        Class::State
    }
}

pub(crate) fn is_idle(f: Facts) -> bool {
    classify(f) == Class::State
}

pub(crate) fn census_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LIST_CENSUS").is_none_or(|v| v != "0"))
}

pub(crate) fn skip_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_SKIP_IDLE_LISTS").is_none_or(|v| v != "0"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Census {
    classes: [u64; CLASSES],
    released: u64,
    run: u64,
    runs: u64,
    in_runs: u64,
}

impl Census {
    pub(crate) fn list(&mut self, class: Class) {
        self.classes[class.index()] += 1;
        if class == Class::Draw {
            self.end_run();
        } else {
            self.run += 1;
        }
    }

    pub(crate) fn released(&mut self) {
        self.released += 1;
    }

    fn end_run(&mut self) {
        if self.run >= 2 {
            self.runs += 1;
            self.in_runs += self.run;
        }
        self.run = 0;
    }

    pub(crate) fn finish(mut self) -> Census {
        self.end_run();
        self
    }
}

static TOTALS: [AtomicU64; CLASSES + 5] = [const { AtomicU64::new(0) }; CLASSES + 5];
const RELEASED: usize = CLASSES;
const RUNS: usize = CLASSES + 1;
const IN_RUNS: usize = CLASSES + 2;
const LEFT_OUT: usize = CLASSES + 3;
const SUBMISSIONS: usize = CLASSES + 4;

static LEFT_OUT_EVER: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(crate) fn left_out_ever() -> u64 {
    LEFT_OUT_EVER.load(Relaxed)
}

pub(crate) fn record(census: Census, left_out: u64) {
    if !census_on() {
        return;
    }
    let census = census.finish();
    for (total, n) in TOTALS.iter().zip(census.classes) {
        total.fetch_add(n, Relaxed);
    }
    TOTALS[RELEASED].fetch_add(census.released, Relaxed);
    TOTALS[RUNS].fetch_add(census.runs, Relaxed);
    TOTALS[IN_RUNS].fetch_add(census.in_runs, Relaxed);
    TOTALS[LEFT_OUT].fetch_add(left_out, Relaxed);
    LEFT_OUT_EVER.fetch_add(left_out, Relaxed);
    TOTALS[SUBMISSIONS].fetch_add(1, Relaxed);
}

pub(crate) const LINE_EVERY: u32 = 5;

pub(crate) fn second(frames: f64) {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    if !census_on() {
        return;
    }
    FRAMES.fetch_add(frames as u64, Relaxed);
    if !(CALLS.fetch_add(1, Relaxed) + 1).is_multiple_of(u64::from(LINE_EVERY)) {
        return;
    }
    let frames = FRAMES.swap(0, Relaxed).max(1) as f64;
    let t = TOTALS.each_ref().map(|c| c.swap(0, Relaxed) as f64 / frames);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the host lists a frame: {:.1} with a draw or dispatch, {:.1} with a copy, clear, write or query and no draw, {:.1} with \
         barriers only, {:.1} with nothing but state, {:.1} given back by the guest unchanged; {:.1} left out of the execute \
         calls as idle{}; {:.1} runs of two or more lists in a row without a draw, {:.1} lists in them; {:.1} submissions",
        t[Class::Draw.index()],
        t[Class::Transfer.index()],
        t[Class::Barrier.index()],
        t[Class::State.index()],
        t[RELEASED],
        t[LEFT_OUT],
        if skip_on() { "" } else { " (KELVAROQ_SKIP_IDLE_LISTS=0: none)" },
        t[RUNS],
        t[IN_RUNS],
        t[SUBMISSIONS],
    );
}
