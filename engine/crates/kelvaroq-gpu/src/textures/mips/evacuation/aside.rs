// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

pub(crate) const WIDE_PCT: u64 = 50;

pub(crate) const ASIDE_SECS: u64 = 60;

pub(crate) fn on_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(crate) fn sparse_at(live: u64, size: u64, pct: u64) -> bool {
    size > 0 && u128::from(live) * 100 <= u128::from(size) * u128::from(pct)
}

#[derive(Debug, Default)]
pub(crate) struct Aside {
    held: HashMap<usize, (u64, u64)>,
    since: u64,
}

impl Aside {
    pub(crate) fn first(
        &mut self,
        heaps: &[(usize, u64, u64)],
        pct: u64,
        now: u64,
    ) -> Option<usize> {
        self.held.retain(|heap, &mut (live, at)| {
            now.saturating_sub(at) < ASIDE_SECS && heaps.iter().any(|h| h.0 == *heap && h.1 == live)
        });
        heaps
            .iter()
            .filter(|h| sparse_at(h.1, h.2, pct) && !self.held.contains_key(&h.0))
            .min_by_key(|h| h.1)
            .map(|h| h.0)
    }

    pub(crate) fn set_aside(&mut self, heap: usize, live: u64, now: u64) {
        self.held.insert(heap, (live, now));
        self.since += 1;
    }

    pub(crate) fn said(&mut self) -> (usize, u64) {
        (self.held.len(), std::mem::take(&mut self.since))
    }
}
