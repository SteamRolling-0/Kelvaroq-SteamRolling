// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub(crate) const WINDOW: usize = 60;

const NOTHING: u32 = u32::MAX;

static MEAN: AtomicU32 = AtomicU32::new(NOTHING);

pub(crate) struct Tally {
    frames: VecDeque<u8>,
}

impl Tally {
    pub(crate) const fn new() -> Tally {
        Tally {
            frames: VecDeque::new(),
        }
    }

    pub(crate) fn push(&mut self, extra: u32) {
        if self.frames.len() == WINDOW {
            self.frames.pop_front();
        }
        self.frames
            .push_back(u8::try_from(extra).unwrap_or(u8::MAX));
    }

    pub(crate) fn clear(&mut self) {
        self.frames.clear();
    }

    pub(crate) fn hundredths(&self) -> Option<u32> {
        let n = self.frames.len() as u32;
        (n > 0).then(|| {
            let sum: u32 = self.frames.iter().map(|&e| u32::from(e)).sum();
            (sum * 100 + n / 2) / n
        })
    }
}

pub(crate) fn publish(tally: Option<&Tally>) {
    MEAN.store(
        tally.and_then(Tally::hundredths).unwrap_or(NOTHING),
        Relaxed,
    );
}

pub fn generated_per_frame() -> Option<f32> {
    let mean = MEAN.load(Relaxed);
    (mean != NOTHING).then(|| mean as f32 / 100.0)
}
