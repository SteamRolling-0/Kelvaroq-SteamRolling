// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub const PART_RANGE: std::ops::RangeInclusive<f32> = 0.2..=1.0;

pub static CROWD: AtomicU32 = AtomicU32::new(ONE);
pub static TRAFFIC: AtomicU32 = AtomicU32::new(ONE);

const ONE: u32 = 0x3F80_0000;

static CROWD_PLACED: AtomicBool = AtomicBool::new(false);
static TRAFFIC_PLACED: AtomicBool = AtomicBool::new(false);
static CROWD_ASKED: AtomicU32 = AtomicU32::new(ONE);
static TRAFFIC_ASKED: AtomicU32 = AtomicU32::new(ONE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Crowd,
    Traffic,
}

impl Group {
    fn cells(self) -> (&'static AtomicU32, &'static AtomicU32, &'static AtomicBool) {
        match self {
            Self::Crowd => (&CROWD, &CROWD_ASKED, &CROWD_PLACED),
            Self::Traffic => (&TRAFFIC, &TRAFFIC_ASKED, &TRAFFIC_PLACED),
        }
    }

    pub fn cell(self) -> usize {
        self.cells().0.as_ptr() as usize
    }
}

pub fn part_of(value: Option<f64>) -> f32 {
    match value {
        Some(v) if v.is_finite() => (v as f32).clamp(*PART_RANGE.start(), *PART_RANGE.end()),
        _ => 1.0,
    }
}

pub fn set(group: Group, value: Option<f64>) {
    let (cell, asked, placed) = group.cells();
    let bits = part_of(value).to_bits();
    asked.store(bits, Ordering::Relaxed);
    if placed.load(Ordering::Acquire) {
        cell.store(bits, Ordering::Relaxed);
    }
}

pub fn placed(group: Group, all: bool) {
    let (cell, asked, placed) = group.cells();
    placed.store(all, Ordering::Release);
    cell.store(if all { asked.load(Ordering::Relaxed) } else { ONE }, Ordering::Relaxed);
}

pub fn available(group: Group) -> bool {
    group.cells().2.load(Ordering::Acquire)
}

pub fn in_force(group: Group) -> f32 {
    f32::from_bits(group.cells().0.load(Ordering::Relaxed))
}
