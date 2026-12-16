// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use windows_sys::Win32::System::Performance::QueryPerformanceCounter;

use super::memory::QUERIES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Clzero,
    ZeroLoop,
    Rdpru,
    Rdpid,
    Monitorx,
    Mwaitx,
    Clwb,
    Extrq,
    Insertq,
    JumpOverClwb,
}

impl Kind {
    fn counter(self) -> &'static AtomicU64 {
        &BY_KIND[self as usize]
    }
}

const NAMES: [&str; 10] =
    ["clzero", "clzero loop", "rdpru", "rdpid", "monitorx", "mwaitx", "clwb", "extrq", "insertq", "replaced clwb"];

static BY_KIND: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
static EMULATED: AtomicU64 = AtomicU64::new(0);
static ZEROED: AtomicU64 = AtomicU64::new(0);

pub(super) fn zeroed(bytes: u64) {
    ZEROED.fetch_add(bytes, Ordering::Relaxed);
}

pub(super) fn note(kind: Kind, at: u64) {
    if kind.counter().fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            target: "kelvaroq_loader::console_insn",
            at = format_args!("{at:#x}"),
            "console instruction: emulating {}",
            NAMES[kind as usize]
        );
    }
    let emulated = EMULATED.fetch_add(1, Ordering::Relaxed) + 1;
    if emulated >= 1 << 16 && emulated.is_power_of_two() {
        tracing::info!(
            target: "kelvaroq_loader::console_insn",
            emulated,
            memory_queries = QUERIES.load(Ordering::Relaxed),
            zeroed_mib = ZEROED.load(Ordering::Relaxed) >> 20,
            "console instructions"
        );
    }
}

pub(super) fn ticks() -> i64 {
    let mut now = 0;
    unsafe { QueryPerformanceCounter(&mut now) };
    now
}

fn counts() -> ([u64; 10], u64) {
    (BY_KIND.each_ref().map(|c| c.load(Ordering::Relaxed)), EMULATED.load(Ordering::Relaxed))
}

pub(super) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("console-insn-census".into()).spawn(census);
        if let Err(e) = spawned {
            tracing::warn!(target: "kelvaroq_loader::console_insn", "console instructions: no census thread: {e}");
        }
    });
}

fn census() {
    let mut since = counts();
    let mut qpc_from = ticks();
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let now = counts();
        let qpc_to = ticks();
        let delta = |kind: Kind| now.0[kind as usize] - since.0[kind as usize];
        let total = now.1 - since.1;
        if total != 0 {
            let named = [Kind::Insertq, Kind::Clzero, Kind::ZeroLoop, Kind::Monitorx, Kind::Mwaitx].map(delta);
            let other = total.saturating_sub(named.iter().sum());
            let [insertq, clzero, zero_loop, monitorx, mwaitx] = named;
            tracing::info!(
                target: "kelvaroq_loader::console_insn",
                qpc_from,
                qpc_to,
                "console instructions: {total} emulated in the last 5 s (insertq {insertq}, clzero {clzero}, \
                 clzero loop {zero_loop}, monitorx {monitorx}, mwaitx {mwaitx}, other {other})"
            );
        }
        since = now;
        qpc_from = qpc_to;
    }
}
