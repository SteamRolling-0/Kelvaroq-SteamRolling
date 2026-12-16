// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use super::{CHOICE, DEFAULT_MODE, Mode};

static NEXT_MODE: AtomicU8 = AtomicU8::new(0);
static NEXT_PEAK: AtomicU32 = AtomicU32::new(0);

pub fn chosen() -> (Mode, u32) {
    CHOICE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or((DEFAULT_MODE, 0))
}

pub fn next_mode() -> Mode {
    match NEXT_MODE.load(Ordering::Relaxed) {
        0 => chosen().0,
        n => Mode::ALL[usize::from(n - 1) % Mode::ALL.len()],
    }
}

pub fn set_next_mode(mode: Mode) {
    NEXT_MODE.store(mode.index() as u8 + 1, Ordering::Relaxed);
}

pub fn next_peak() -> u32 {
    match NEXT_PEAK.load(Ordering::Relaxed) {
        0 => chosen().1,
        n => n - 1,
    }
}

pub fn set_next_peak(nits: u32) {
    NEXT_PEAK.store(nits.saturating_add(1), Ordering::Relaxed);
}
