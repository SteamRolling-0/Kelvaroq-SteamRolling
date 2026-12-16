// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod series;

use std::ffi::OsStr;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub(crate) use series::Gpu;
use series::{Events, Series, Span, peak};

struct Probe {
    epoch: Instant,
    series: Mutex<Series>,
}

impl Probe {
    fn new(value: Option<&OsStr>) -> Option<Self> {
        (value == Some(OsStr::new("1"))).then(|| Self {
            epoch: Instant::now(),
            series: Mutex::default(),
        })
    }

    fn now(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64 + 1
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Series> {
        self.series.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn anchor(&self) {
        let (mut qpc_ticks, mut qpc_hz) = (0, 0);
        let before_us = self.now();
        let ok = unsafe {
            QueryPerformanceCounter(&mut qpc_ticks) != 0
                && QueryPerformanceFrequency(&mut qpc_hz) != 0
        };
        let after_us = self.now();
        if ok && qpc_hz > 0 {
            tracing::info!(qpc_ticks, qpc_hz, before_us, after_us, "load stall clock");
        }
    }
}

static PROBE: OnceLock<Option<Probe>> = OnceLock::new();

pub(super) fn start() {
    PROBE.get_or_init(|| {
        let probe = Probe::new(std::env::var_os("KELVAROQ_LOAD_STALL_DIAG").as_deref());
        tracing::info!("KELVAROQ_LOAD_STALL_DIAG={}", u8::from(probe.is_some()));
        if let Some(p) = &probe {
            p.anchor();
        }
        probe
    });
}

#[inline]
fn probe() -> Option<&'static Probe> {
    PROBE.get()?.as_ref()
}

#[inline]
pub(crate) fn stamp() -> u64 {
    probe().map_or(0, Probe::now)
}

fn record(start: u64, observe: impl FnOnce(&mut Events, Span)) {
    if start != 0
        && let Some(p) = probe()
    {
        let mut series = p.lock();
        observe(
            &mut series.events,
            Span {
                start,
                end: p.now(),
            },
        );
    }
}

pub(crate) fn presented(start: u64, generated: bool) {
    record(start, |e, span| e.presented(generated, span));
}

pub(crate) fn releasing_at_present(start: u64) {
    record(start, |e, span| e.release = Some(span));
}

pub(crate) fn object_prepared(start: u64) {
    record(start, |e, span| {
        peak(&mut e.object_prep, span);
    });
}

pub(crate) fn sending(origin: &'static str) {
    if let Some(p) = probe() {
        p.lock().send(p.now(), origin);
    }
}

#[derive(Default)]
pub(crate) struct Head(AtomicU64);

#[derive(Clone, Copy)]
pub(crate) enum Gate {
    Value,
    Fence,
}

impl Head {
    pub(crate) fn blocked(&self) {
        if let Some(p) = probe() {
            self.note(|| p.now());
        }
    }

    fn note(&self, now: impl FnOnce() -> u64) {
        if self.0.load(Relaxed) == 0 {
            self.0.store(now(), Relaxed);
        }
    }

    pub(crate) fn released(&self, gate: Gate, flushed: bool) {
        let Some(p) = probe() else { return };
        let start = self.0.swap(0, Relaxed);
        if start == 0 && !flushed {
            return;
        }
        let mut series = p.lock();
        gate.record(&mut series.events, start, p.now(), flushed);
    }
}

impl Gate {
    fn record(self, events: &mut Events, start: u64, end: u64, flushed: bool) {
        let (longest, count) = match self {
            Self::Value => (&mut events.value, &mut events.unmet_values),
            Self::Fence => (&mut events.fence, &mut events.flushed_fences),
        };
        if start != 0 {
            peak(longest, Span { start, end });
        }
        if flushed {
            *count = count.saturating_add(1);
        }
    }
}

pub(crate) fn flushed_run() {
    if let Some(p) = probe() {
        let runs = &mut p.lock().events.flushed_runs;
        *runs = runs.saturating_add(1);
    }
}

pub(crate) fn end(title: u64, timed: Option<u64>, deferred: bool) {
    if let Some(p) = probe() {
        let suspended = crate::presentation::framegen::automatic::holding();
        let mut series = p.lock();
        series.events.curtain = crate::overlay::curtain::drawn();
        series.end(title, timed, p.now(), deferred, suspended);
    }
}

pub(crate) fn card(timed: u64, ended: u64, sample: impl FnOnce() -> Option<Gpu>) {
    if let Some(p) = probe() {
        p.lock().card(timed, ended, sample());
    }
}

pub(crate) fn report(finish: bool) {
    let Some(p) = probe() else { return };
    loop {
        let Some(report) = p.lock().next(finish) else {
            break;
        };
        tracing::info!(limit = report.limit, "load stall {report}");
    }
}
