// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

pub(super) fn marked_writes() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_LOD_COPY_SOURCE").is_ok_and(|v| v.trim() == "0"))
}

pub(super) fn mark(v: f32) -> f32 {
    let mut v = v;
    while v.is_finite() && v > f32::MIN_POSITIVE && format!("{v:.2e}").parse::<f32>() == Ok(v) {
        v = f32::from_bits(v.to_bits() - 1);
    }
    v
}

pub(super) const PART_RANGE: std::ops::RangeInclusive<f64> = 0.5..=1.0;

static AT: AtomicUsize = AtomicUsize::new(0);
static HELD: AtomicU32 = AtomicU32::new(0);
static SAID: AtomicU32 = AtomicU32::new(0);
const MOST_LINES: u32 = 4;

pub(super) fn at(address: usize) {
    AT.store(address, Ordering::Release);
}

pub(super) fn known() -> bool {
    AT.load(Ordering::Acquire) != 0
}

pub(super) fn scaled(base: f64, part: Option<f64>) -> Option<f64> {
    scaled_with(base, part, marked_writes())
}

fn scaled_with(base: f64, part: Option<f64>, marked: bool) -> Option<f64> {
    let part = part.filter(|p| p.is_finite())?.clamp(*PART_RANGE.start(), *PART_RANGE.end());
    (part < 1.0 && base.is_finite() && base > 0.0).then(|| {
        let v = (base * part) as f32;
        f64::from(if marked { mark(v) } else { v })
    })
}

pub(super) fn hold(value: Option<f64>) {
    let bits = value.map(|v| v as f32).filter(|v| v.is_finite() && *v > 0.0).map_or(0, f32::to_bits);
    HELD.store(bits, Ordering::Relaxed);
}

#[cfg(test)]
pub(super) fn held() -> Option<f32> {
    let bits = HELD.load(Ordering::Relaxed);
    (bits != 0).then(|| f32::from_bits(bits))
}

pub(super) fn keep() {
    let want = HELD.load(Ordering::Relaxed);
    if want == 0 {
        return;
    }
    let at = AT.load(Ordering::Acquire);
    if at == 0 {
        return;
    }
    let cell = at as *mut u32;
    let now = unsafe { cell.read_volatile() };
    if now == want {
        return;
    }
    unsafe { cell.write_volatile(want) };
    if SAID.fetch_add(1, Ordering::Relaxed) < MOST_LINES {
        tracing::info!(
            "draw distance: the world's LOD scale was {} (the title's), held at {}",
            f32::from_bits(now),
            f32::from_bits(want)
        );
    }
}
