// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

pub(crate) const WORK: u64 = 4;
pub(crate) const MESH: u64 = 16;
const DEFAULT_UNITS: u64 = 256;
const MIN_UNITS: u64 = 32;
const MAX_UNITS: u64 = 4096;

static VENDOR: AtomicU32 = AtomicU32::new(0);

static CUTS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Auto,
    Off,
    On,
}

fn asked_of(value: Option<&str>) -> Asked {
    match value.map(str::trim) {
        Some("0") => Asked::Off,
        Some("1") => Asked::On,
        _ => Asked::Auto,
    }
}

fn decide(asked: Asked, vendor: u32) -> bool {
    match asked {
        Asked::Off => false,
        Asked::On => true,
        Asked::Auto => vendor == 0x8086,
    }
}

fn units_of(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_UNITS, |u| u.clamp(MIN_UNITS, MAX_UNITS))
}

fn asked() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| asked_of(std::env::var("KELVAROQ_ARC_COMMANDS").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn configure(vendor: u32) {
    VENDOR.store(vendor, Relaxed);
    let on = decide(asked(), vendor);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        on,
        vendor = format_args!("{vendor:#06x}"),
        units = units(),
        "Arc command memory: title lists cut into host lists of at most this many units, one allocator per host list, \
         allocators and host lists kept (KELVAROQ_ARC_COMMANDS: auto on Intel cards, 0 off, 1 on)"
    );
}

pub(crate) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    decide(asked(), VENDOR.load(Relaxed))
}

pub(crate) fn units() -> u64 {
    static UNITS: OnceLock<u64> = OnceLock::new();
    if !on() {
        return 0;
    }
    *UNITS.get_or_init(|| units_of(std::env::var("KELVAROQ_ARC_LIST_UNITS").ok().as_deref()))
}

pub(crate) fn goes_on(limit: u64, so_far: u64, units: u64) -> bool {
    limit > 0 && so_far > 0 && so_far.saturating_add(units) > limit
}

pub(crate) fn per_list() -> bool {
    on()
}

pub(crate) fn keep() -> bool {
    on()
}

pub(crate) fn cut_made(units: u64) {
    let n = CUTS.fetch_add(1, Relaxed) + 1;
    if n <= 2 || n.is_power_of_two() {
        tracing::info!(target: "kelvaroq_gpu::host", cuts = n, units, "Arc command memory: a title list goes on in another host list");
    }
}

pub(crate) fn canonical_va(va: u64) -> u64 {
    if va >> 47 == 1 {
        va | 0xFFFF_0000_0000_0000
    } else {
        va
    }
}
