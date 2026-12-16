// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::heap_ranges::HeapRanges;

pub struct CompareSlots {
    capacity: u32,
    tail: u32,
    free: Option<HeapRanges>,
}

impl CompareSlots {
    pub fn new(capacity: u32, recycle: bool) -> Self {
        Self {
            capacity,
            tail: 0,
            free: recycle.then(|| HeapRanges::new(u64::from(capacity))),
        }
    }

    pub fn reserve(&mut self, words: u32) -> Option<u32> {
        if words == 0 {
            return None;
        }
        if let Some(free) = &mut self.free {
            return free.alloc(u64::from(words), 1).map(|at| at as u32);
        }
        let at = self.tail;
        let end = at.checked_add(words)?;
        if end > self.capacity {
            return None;
        }
        self.tail = end;
        Some(at)
    }

    pub fn release(&mut self, at: u32, words: u32) {
        if let Some(free) = &mut self.free {
            free.release(u64::from(at), u64::from(words));
        }
    }

    pub fn drained(&mut self) {
        debug_assert!(self.free.as_ref().is_none_or(|free| free.used() == 0));
        self.tail = 0;
    }

    pub fn more_than_half_used(&self) -> bool {
        let used = self
            .free
            .as_ref()
            .map_or(u64::from(self.tail), HeapRanges::used);
        used * 2 > u64::from(self.capacity)
    }
}
