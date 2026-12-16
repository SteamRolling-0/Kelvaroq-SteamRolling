// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use super::Luminance;

pub const PAPER_WHITES: [u32; 7] = [80, 100, 150, 200, 250, 300, 400];
pub const DEFAULT_PAPER: u32 = 200;
pub const BLACKS: [u32; 7] = [0, 1, 10, 50, 100, 500, 1000];
pub const BLACK_UNIT: f32 = 10_000.0;

static TONE: Mutex<Option<(u32, u32)>> = Mutex::new(None);
static NEXT_PAPER: AtomicU32 = AtomicU32::new(0);
static NEXT_BLACK: AtomicU32 = AtomicU32::new(0);

pub fn configure_tone(paper: u32, black: u32) {
    *TONE.lock().unwrap_or_else(|e| e.into_inner()) = Some((paper, black));
}

pub fn chosen_tone() -> (u32, u32) {
    TONE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .unwrap_or((DEFAULT_PAPER, 0))
}

pub fn black_asked() -> u32 {
    chosen_tone().1
}

pub fn paper_white(variable: Option<&str>, configured: u32) -> f32 {
    variable
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| (80.0..=500.0).contains(v))
        .unwrap_or_else(|| {
            if PAPER_WHITES.contains(&configured) {
                configured as f32
            } else {
                super::UI_WHITE
            }
        })
}

pub fn paper_forced() -> Option<u32> {
    let nits = std::env::var(super::UI_SWITCH)
        .ok()?
        .trim()
        .parse::<f32>()
        .ok()?;
    (80.0..=500.0)
        .contains(&nits)
        .then_some(nits.round() as u32)
}

pub fn next_paper() -> u32 {
    match NEXT_PAPER.load(Ordering::Relaxed) {
        0 => chosen_tone().0,
        n => n - 1,
    }
}

pub fn set_next_paper(nits: u32) {
    NEXT_PAPER.store(nits.saturating_add(1), Ordering::Relaxed);
}

pub fn next_black() -> u32 {
    match NEXT_BLACK.load(Ordering::Relaxed) {
        0 => chosen_tone().1,
        n => n - 1,
    }
}

pub fn set_next_black(units: u32) {
    NEXT_BLACK.store(units.saturating_add(1), Ordering::Relaxed);
}

impl Luminance {
    pub fn with_black(self, units: u32) -> Luminance {
        let min = units as f32 / BLACK_UNIT;
        if units == 0 || min > 1.0 || min >= self.max {
            return self;
        }
        Luminance { min, ..self }
    }
}
