// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct AtomicPair(AtomicU64);

impl AtomicPair {
    pub(super) const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    fn pack(dx: i32, dy: i32) -> u64 {
        u64::from(dx as u32) | (u64::from(dy as u32) << 32)
    }

    fn unpack(bits: u64) -> (i32, i32) {
        (bits as u32 as i32, (bits >> 32) as u32 as i32)
    }

    pub(super) fn add(&self, dx: i32, dy: i32) {
        if dx == 0 && dy == 0 {
            return;
        }
        let mut current = self.0.load(Ordering::Relaxed);
        loop {
            let (x, y) = Self::unpack(current);
            let next = Self::pack(x.wrapping_add(dx), y.wrapping_add(dy));
            match self
                .0
                .compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(actual) => current = actual,
            }
        }
    }

    pub(super) fn take(&self) -> (i32, i32) {
        Self::unpack(self.0.swap(0, Ordering::AcqRel))
    }

    pub(super) fn peek(&self) -> (i32, i32) {
        Self::unpack(self.0.load(Ordering::Acquire))
    }
}

const BLEND_US: u64 = 1_500;
const TICK_LATCH_US: u64 = 50_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Blend {
    block: usize,
    at_us: u64,
    engine_ms: u32,
    taken: (i32, i32),
}

impl Blend {
    pub(super) fn take(
        &mut self,
        block: usize,
        now_us: u64,
        engine_ms: u32,
        fresh: impl FnOnce() -> (i32, i32),
    ) -> (i32, i32) {
        let age = now_us.saturating_sub(self.at_us);
        let same_tick = engine_ms != 0 && self.engine_ms == engine_ms && age < TICK_LATCH_US;
        let blends_in_time = block != self.block && age < BLEND_US;
        if block != 0 && self.block != 0 && (same_tick || blends_in_time) {
            return self.taken;
        }
        let taken = fresh();
        *self = Blend {
            block,
            at_us: now_us,
            engine_ms,
            taken,
        };
        taken
    }
}

pub(super) static BLEND: Mutex<Blend> = Mutex::new(Blend {
    block: 0,
    at_us: 0,
    engine_ms: 0,
    taken: (0, 0),
});
