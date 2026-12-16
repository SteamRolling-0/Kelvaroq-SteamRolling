// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicU32, AtomicU64};

static RINGS: AtomicU64 = AtomicU64::new(0);

pub(crate) struct SlotRing {
    serial: u64,
    count: u32,
    taken: Mutex<(u32, Vec<bool>)>,
    free: AtomicU32,
    too_long: AtomicU32,
}

impl SlotRing {
    pub(crate) fn new(count: u32, reserved: u32) -> Self {
        Self {
            serial: RINGS.fetch_add(1, Relaxed) + 1,
            count,
            taken: Mutex::new((0, (0..count).map(|at| at < reserved).collect())),
            free: AtomicU32::new(count.saturating_sub(reserved)),
            too_long: AtomicU32::new(u32::MAX),
        }
    }

    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    #[cfg(any(test, feature = "diagnostics"))]
    pub(crate) fn free(&self) -> u32 {
        self.free.load(Relaxed)
    }

    pub(crate) fn take(&self, n: u32) -> Option<u32> {
        if n == 0 || n > self.count {
            return None;
        }
        let mut guard = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        let (next, taken) = &mut *guard;
        let enough = self.free.load(Relaxed) >= n && n < self.too_long.load(Relaxed);
        let count = self.count as usize;
        let n = n as usize;
        let starts = (*next as usize..count).chain(0..*next as usize);
        let mut run = 0;
        let mut found = None;
        let mut last = usize::MAX;
        for at in starts.take(if enough { count } else { 0 }) {
            if at != last.wrapping_add(1) {
                run = 0;
            }
            last = at;
            run = if taken[at] { 0 } else { run + 1 };
            if run == n {
                found = Some(at + 1 - n);
                break;
            }
        }
        let Some(first) = found else {
            if enough {
                self.too_long.fetch_min(n as u32, Relaxed);
            }
            return None;
        };
        taken[first..first + n].fill(true);
        self.free.fetch_sub(n as u32, Relaxed);
        *next = ((first + n) % count) as u32;
        Some(first as u32)
    }

    pub(crate) fn give_back<R>(
        &self,
        serial: u64,
        first: u32,
        n: u32,
        parked: &[Mutex<Option<R>>],
    ) -> Vec<R> {
        if serial != self.serial {
            return Vec::new();
        }
        let first = first as usize;
        let end = first.saturating_add(n as usize).min(self.count as usize);
        let old: Vec<R> = parked
            .get(first..end)
            .into_iter()
            .flatten()
            .filter_map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).take())
            .collect();
        let mut guard = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slots) = guard.1.get_mut(first..end) {
            let given = slots.iter().filter(|taken| **taken).count() as u32;
            self.free.fetch_add(given, Relaxed);
            self.too_long.store(u32::MAX, Relaxed);
            slots.fill(false);
        }
        drop(guard);
        #[cfg(test)]
        tests::given_back();
        old
    }
}
