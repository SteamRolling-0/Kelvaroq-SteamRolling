// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use super::Host;

const LIMIT: usize = 16;
static DEPTH: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static FULL: AtomicU64 = AtomicU64::new(0);
static FULL_SAID: AtomicU64 = AtomicU64::new(0);
static TITLE_NS: AtomicU64 = AtomicU64::new(0);
static TITLE_PREP: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static JOBS: AtomicU64 = AtomicU64::new(0);
static CAPTURE: AtomicU64 = AtomicU64::new(0);

fn requested(value: Option<&OsStr>) -> bool {
    value != Some(OsStr::new("0"))
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var_os("KELVAROQ_SUBMIT_AHEAD").as_deref()))
}

pub(crate) fn available() -> bool {
    enabled() && super::lining() && super::records()
}

thread_local! {
    static IN_EXECUTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) struct Execute(bool);

pub(crate) fn title_call() -> Option<Execute> {
    enabled().then(|| Execute(IN_EXECUTE.replace(true)))
}

impl Drop for Execute {
    fn drop(&mut self) {
        IN_EXECUTE.set(self.0);
    }
}

pub(super) fn pressure(wait: std::time::Duration) {
    if IN_EXECUTE.get() {
        TITLE_NS.fetch_add(wait.as_nanos() as u64, Ordering::Relaxed);
    }
}

pub(in crate::host) fn prepared(elapsed: std::time::Duration) {
    if IN_EXECUTE.get() {
        TITLE_PREP.fetch_add(elapsed.as_nanos() as u64, Ordering::Relaxed);
    }
}

pub(crate) struct Credit {
    begin: Instant,
}

pub(crate) fn try_reserve() -> Option<Credit> {
    let taken = DEPTH.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
        (n < LIMIT).then_some(n + 1)
    });
    match taken {
        Ok(before) => {
            PEAK.fetch_max(before as u64 + 1, Ordering::Relaxed);
            Some(Credit {
                begin: Instant::now(),
            })
        }
        Err(_) => {
            FULL.fetch_add(1, Ordering::Relaxed);
            None
        }
    }
}

impl Drop for Credit {
    fn drop(&mut self) {
        DEPTH.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(in crate::host) struct Job {
    _credit: Credit,
    run: Box<dyn FnOnce(&Host) + Send>,
}

impl Credit {
    pub(crate) fn submit(self, run: impl FnOnce(&Host) + Send + 'static) {
        CAPTURE.fetch_add(self.begin.elapsed().as_nanos() as u64, Ordering::Relaxed);
        super::line_up(super::Call::Prepare(Job {
            _credit: self,
            run: Box::new(run),
        }));
    }
}

impl Job {
    pub(super) fn run(self, host: &Host) {
        let begin = Instant::now();
        (self.run)(host);
        BUSY.fetch_add(begin.elapsed().as_nanos() as u64, Ordering::Relaxed);
        JOBS.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Observe {
    Fence,
    Event,
    CpuSignal,
    Present,
    Map,
    Read,
    Removal,
}

const CAUSES: usize = Observe::Removal as usize + 1;
static DRAINS: [AtomicU64; CAUSES] = [const { AtomicU64::new(0) }; CAUSES];
static DRAIN_NS: [AtomicU64; CAUSES] = [const { AtomicU64::new(0) }; CAUSES];

pub(crate) fn observe(why: Observe) {
    if enabled()
        && !super::RUNNER.get()
        && let Some(wait) = super::LINE.drain()
    {
        DRAINS[why as usize].fetch_add(1, Ordering::Relaxed);
        DRAIN_NS[why as usize].fetch_add(wait.as_nanos() as u64, Ordering::Relaxed);
    }
}

pub(crate) fn map_observed() {
    if !map_without_drain() {
        observe(Observe::Map);
    }
}

fn map_without_drain() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var_os("KELVAROQ_MAP_WITHOUT_DRAIN").as_deref());
        if enabled() {
            tracing::info!(
                on,
                "submit ahead: a title's Map {} (KELVAROQ_MAP_WITHOUT_DRAIN{})",
                if on {
                    "waits only for the write-back of a mapped buffer written in flight"
                } else {
                    "waits for the whole line of the card's calls"
                },
                if on { "=0: the whole line, as before" } else { "=0" }
            );
        }
        on
    })
}

pub(crate) fn mapped_buffer(from: usize, bytes: usize) {
    let to = from.saturating_add(bytes);
    if !enabled() || !crate::host::flights_write(from, to) {
        return;
    }
    let began = Instant::now();
    #[cfg(test)]
    tests::READING.store(true, Ordering::Release);
    use crate::host::{behind_flights, flights};
    flights::relay_wait(flights::WHY_READ, |line| {
        !behind_flights::touches(&line.written, from, to)
    });
    DRAINS[Observe::Read as usize].fetch_add(1, Ordering::Relaxed);
    DRAIN_NS[Observe::Read as usize]
        .fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

pub(super) fn line(frames: f64, worker_us: u64, fifo_peak: usize, room_us: u64) {
    if !enabled() {
        return;
    }
    let take = |counter: &AtomicU64| counter.swap(0, Ordering::Relaxed) as f64 / frames;
    let ms = |counter: &AtomicU64| take(counter) / 1e6;
    let peak = PEAK.swap(DEPTH.load(Ordering::Relaxed) as u64, Ordering::Relaxed);
    let full = FULL.load(Ordering::Relaxed);
    let inline = full.wrapping_sub(FULL_SAID.swap(full, Ordering::Relaxed)) as f64 / frames;
    let drains = DRAINS.each_ref().map(take);
    let waits = DRAIN_NS.each_ref().map(ms);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "submit ahead per frame over {frames:.0} frames: worker {:.3} ms including {:.3} ms preparing {:.2} jobs, job capture {:.3} ms, title ECL preparation {:.3} ms, \
         peak {peak}/{LIMIT} jobs, {:.2} prepared inline because full, FIFO peak {fifo_peak}, \
         FIFO room waits {:.3} ms (title ECL {:.3} ms), \
         forced drains (fence, event, CPU signal, present, map, read, removal) {drains:.3?} waits {waits:.3?} ms",
        worker_us as f64 / frames / 1e3, ms(&BUSY), take(&JOBS), ms(&CAPTURE), ms(&TITLE_PREP),
        inline, room_us as f64 / frames / 1e3, ms(&TITLE_NS),
    );
}
