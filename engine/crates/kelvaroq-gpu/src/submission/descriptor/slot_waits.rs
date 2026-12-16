// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicU64, AtomicUsize};

pub(crate) struct Parked {
    words: Vec<AtomicU64>,
}

impl Parked {
    pub(crate) fn new(slots: u32) -> Self {
        Parked {
            words: (0..slots.div_ceil(64)).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    fn word(&self, slot: u32) -> Option<(&AtomicU64, u64)> {
        Some((self.words.get(slot as usize / 64)?, 1 << (slot % 64)))
    }

    pub(crate) fn park(&self, slot: u32) {
        if let Some((word, bit)) = self.word(slot) {
            word.fetch_or(bit, Relaxed);
        }
    }

    pub(crate) fn unpark(&self, slot: u32) -> bool {
        self.word(slot)
            .is_some_and(|(word, bit)| word.fetch_and(!bit, Relaxed) & bit != 0)
    }

    pub(crate) fn parked(&self, slot: u32) -> bool {
        self.word(slot)
            .is_some_and(|(word, bit)| word.load(Relaxed) & bit != 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Clear {
    pub(crate) slot: u32,
    pub(crate) key: u64,
    pub(crate) started: u64,
}

#[derive(Default)]
pub(crate) struct Pending {
    waiting: Mutex<Vec<Clear>>,
    count: AtomicUsize,
}

impl Pending {
    pub(crate) fn decide(&self, clear: Clear) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        waiting.retain(|c| c.slot != clear.slot);
        waiting.push(clear);
        self.count.store(waiting.len(), Relaxed);
    }

    pub(crate) fn cancel(&self, slot: u32) -> bool {
        if self.count.load(Relaxed) == 0 {
            return false;
        }
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let before = waiting.len();
        waiting.retain(|c| c.slot != slot);
        self.count.store(waiting.len(), Relaxed);
        waiting.len() != before
    }

    pub(crate) fn due(&self, finished: u64) -> Vec<Clear> {
        if self.count.load(Relaxed) == 0 {
            return Vec::new();
        }
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let (due, keep) = std::mem::take(&mut *waiting)
            .into_iter()
            .partition(|c| c.started <= finished);
        *waiting = keep;
        self.count.store(waiting.len(), Relaxed);
        due
    }
}
