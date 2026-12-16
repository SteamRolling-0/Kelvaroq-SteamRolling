// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| enabled(std::env::var("KELVAROQ_STALL_CONTEXT").ok().as_deref()))
}

fn enabled(asked: Option<&str>) -> bool {
    asked.is_none_or(|value| value.trim() != "0")
}

static TICK_IN_MS: AtomicU64 = AtomicU64::new(0);
static TICK_OUT_MS: AtomicU64 = AtomicU64::new(0);
static TICK_INSIDE: AtomicBool = AtomicBool::new(false);

pub(crate) fn game_tick(entered: bool) {
    if on() {
        let stamp = if entered { &TICK_IN_MS } else { &TICK_OUT_MS };
        stamp.store(super::read_coarse_clock().max(1), Relaxed);
        TICK_INSIDE.store(entered, Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tick {
    NotYet,
    Inside(u64),
    Returned(u64),
}

impl Tick {
    fn at(now_ms: u64) -> Tick {
        match TICK_IN_MS.load(Relaxed) {
            0 => Tick::NotYet,
            entered if TICK_INSIDE.load(Relaxed) => Tick::Inside(now_ms.saturating_sub(entered)),
            _ => Tick::Returned(now_ms.saturating_sub(TICK_OUT_MS.load(Relaxed))),
        }
    }
}

static BENCH: Mutex<Option<(String, usize, u64)>> = Mutex::new(None);

static ENDED_AT_MS: AtomicU64 = AtomicU64::new(0);
static LASTED_MS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn bench_phase(zone: usize, phase: &str) {
    if on() {
        record_phase(zone, phase, super::read_clock_ms());
    }
}

fn record_phase(zone: usize, phase: &str, at: u64) {
    let mut held = BENCH.lock().unwrap_or_else(|e| e.into_inner());
    match held.as_mut() {
        Some((name, z, since)) => {
            name.clear();
            name.push_str(phase);
            (*z, *since) = (zone, at);
        }
        None => *held = Some((phase.to_owned(), zone, at)),
    }
}

pub(super) fn resumed(now_ms: u64, lasted_ms: u64) {
    LASTED_MS.store(lasted_ms, Relaxed);
    ENDED_AT_MS.store(now_ms.max(1), Relaxed);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Curtain {
    Down,
    Rising,
    Opaque,
}

impl Curtain {
    fn now() -> Curtain {
        match (
            crate::overlay::curtain::drawn(),
            crate::overlay::curtain::opaque(),
        ) {
            (false, _) => Curtain::Down,
            (true, false) => Curtain::Rising,
            (true, true) => Curtain::Opaque,
        }
    }
}

pub(super) fn describe(now_ms: u64) -> String {
    let bench = BENCH.try_lock().ok().and_then(|held| held.clone());
    let ended = ENDED_AT_MS.load(Relaxed);
    let stand = (ended != 0).then(|| (now_ms.saturating_sub(ended), LASTED_MS.load(Relaxed)));
    words(
        bench
            .as_ref()
            .map(|(name, zone, since)| (name.as_str(), *zone, now_ms.saturating_sub(*since))),
        Curtain::now(),
        Tick::at(now_ms),
        stand,
    )
}

pub(super) fn words(
    bench: Option<(&str, usize, u64)>,
    curtain: Curtain,
    tick: Tick,
    stand: Option<(u64, u64)>,
) -> String {
    let bench = match bench {
        Some((phase, zone, ms)) => {
            format!("benchmark phase {phase} (zone {zone}) for {} s", ms / 1000)
        }
        None => "no benchmark phase".to_owned(),
    };
    let curtain = match curtain {
        Curtain::Down => "world curtain down",
        Curtain::Rising => "world curtain up, not yet opaque",
        Curtain::Opaque => "world curtain up and opaque",
    };
    let tick = match tick {
        Tick::NotYet => "no game tick yet".to_owned(),
        Tick::Inside(ms) => format!("the game tick entered {ms} ms ago and not returned"),
        Tick::Returned(ms) => format!("the game tick returned {ms} ms ago"),
    };
    let stand = match stand {
        Some((ago, lasted)) => format!(
            "frames last resumed {} s ago after a stand of {lasted} ms",
            ago / 1000
        ),
        None => "no earlier stand".to_owned(),
    };
    format!("{bench}; {curtain}; {tick}; {stand}")
}
