// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{LazyLock, Mutex};

const WINDOW_US: u64 = 5_000_000;
const GAP_US: u64 = 2_000_000;

static METER: LazyLock<Meter> = LazyLock::new(|| {
    let value = std::env::var("KELVAROQ_CITY_RATE_DIAG").ok();
    Meter::new(value.as_deref(), || {
        crate::overlay::bench::run_dir().is_some()
    })
});

struct Meter(Option<Mutex<Option<Window>>>);

#[derive(Clone, Copy)]
struct Sample {
    at_us: u64,
    counts: [u64; 5],
    suspended: bool,
}

struct Window {
    first: Sample,
    last_us: u64,
}

#[derive(Debug)]
struct Rates {
    from_us: u64,
    to_us: u64,
    base: f64,
    displayed: f64,
    counts: [u64; 5],
    suspended: bool,
}

impl Meter {
    fn new(value: Option<&str>, benchmark: impl FnOnce() -> bool) -> Self {
        Self((value == Some("1") && !benchmark()).then(|| Mutex::new(None)))
    }

    fn reset(&self) {
        if let Some(window) = &self.0 {
            *window.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    fn sample(&self, read: impl FnOnce() -> Sample) -> Option<Rates> {
        let mut held = self.0.as_ref()?.lock().unwrap_or_else(|e| e.into_inner());
        let now = read();
        let next = Window {
            first: now,
            last_us: now.at_us,
        };
        let Some(window) = held.as_mut() else {
            *held = Some(next);
            return None;
        };
        let step = now.at_us.saturating_sub(window.last_us);
        let first = window.first;
        if step == 0 || step >= GAP_US || first.suspended != now.suspended {
            *held = Some(next);
            return None;
        }
        window.last_us = now.at_us;
        let elapsed = now.at_us - first.at_us;
        if elapsed < WINDOW_US {
            return None;
        }
        *held = Some(next);
        let counts = std::array::from_fn(|i| now.counts[i].saturating_sub(first.counts[i]));
        let [_, _, shown, frames, _] = counts;
        if frames < 2 {
            return None;
        }
        let seconds = elapsed as f64 / 1e6;
        Some(Rates {
            from_us: first.at_us,
            to_us: now.at_us,
            base: frames as f64 / seconds,
            displayed: shown as f64 / seconds,
            counts,
            suspended: now.suspended,
        })
    }
}

pub(crate) fn reset() {
    METER.reset();
}

pub(crate) fn second(world: bool) {
    if !world {
        reset();
        return;
    }
    if let Some(rates) = METER.sample(|| Sample {
        at_us: crate::host::now_us(),
        counts: super::TALLY.counts(),
        suspended: crate::presentation::framegen::automatic::holding(),
    }) {
        let [calls, taken, shown, frames, provider] = rates.counts;
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "city rate: us={}..{} base={:.2} displayed={:.2} frames={frames} shown={shown} \
             calls={calls} taken={taken} provider={provider} suspended={}",
            rates.from_us, rates.to_us, rates.base, rates.displayed, rates.suspended,
        );
    }
}
