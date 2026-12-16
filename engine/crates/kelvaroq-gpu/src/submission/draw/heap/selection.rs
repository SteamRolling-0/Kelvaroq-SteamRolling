// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Instant;

use super::Picks;
use super::watch::Watch;
use super::watch_stats::Search;

pub(super) fn joined(mut ranges: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    ranges.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

pub(super) fn meets(joined: &[(u64, u64)], (start, end): (u64, u64)) -> bool {
    let k = joined.partition_point(|r| r.1 <= start);
    joined.get(k).is_some_and(|r| r.0 < end)
}

pub(super) struct Selection {
    pub(super) slots: Vec<u32>,
    pub(super) why: [u64; 5],
    pub(super) all: bool,
    pub(super) search: Search,
    recheck: Option<Vec<Watch>>,
}

impl Selection {
    pub(super) fn sort(&mut self) {
        self.slots.sort_unstable();
        self.slots.dedup();
        if self.all {
            self.why[3] = self.slots.len() as u64;
        }
    }

    #[cfg(any(feature = "diagnostics", test))]
    pub(super) fn sweep(&mut self, swept: Vec<u32>) {
        let named = self.slots.len();
        for slot in swept {
            if self.slots[..named].binary_search(&slot).is_err() {
                self.slots.push(slot);
            }
        }
        self.why[4] = (self.slots.len() - named) as u64;
    }

    pub(super) fn recover<T>(&mut self, picks: &Picks<T>, done: usize) {
        let Some(changes) = self.recheck.take() else {
            return;
        };
        let started = Instant::now();
        let mut found = Vec::new();
        picks.scan(&changes, &mut found);
        self.search.candidates += picks.by_watch.len();
        let mut named = self.slots.clone();
        named.sort_unstable();
        found.retain(|s| named.binary_search(s).is_err());
        if !found.is_empty() {
            self.search.slots += found.len();
            self.why[2] += found.len() as u64;
            self.slots.extend(found);
            self.slots[done..].sort_unstable();
        }
        self.search.ns += started.elapsed().as_nanos() as u64;
    }
}

impl<T> Picks<T> {
    fn scan(&self, changes: &[Watch], slots: &mut Vec<u32>) {
        for (watch, at) in &self.by_watch {
            if meets(changes, *watch) {
                slots.extend(at.iter().copied());
            }
        }
    }

    fn indexed(&mut self, changes: &[Watch], slots: &mut Vec<u32>) -> Option<usize> {
        let candidates = self
            .index
            .as_mut()?
            .candidates(changes, self.by_watch.len())?;
        for &watch in candidates {
            if meets(changes, watch) {
                slots.extend(self.by_watch.get(&watch)?.iter().copied());
            }
        }
        Some(candidates.len())
    }

    #[cfg(test)]
    pub(super) fn select(
        &mut self,
        written: &[u32],
        changes: Option<Vec<Watch>>,
        entries: Option<Vec<u32>>,
        heap_slots: impl FnOnce() -> Vec<u32>,
    ) -> Selection {
        self.select_pass(written, changes, entries, heap_slots, true)
    }

    pub(super) fn select_pass(
        &mut self,
        written: &[u32],
        changes: Option<Vec<Watch>>,
        entries: Option<Vec<u32>>,
        heap_slots: impl FnOnce() -> Vec<u32>,
        measure: bool,
    ) -> Selection {
        let mut selected = Selection {
            slots: written.to_vec(),
            why: [0; 5],
            all: false,
            search: Search::default(),
            recheck: None,
        };
        if measure {
            selected.search.distinct = self.by_watch.len();
        }
        let slots = &mut selected.slots;
        let (1.., Some(changes), Some(entries)) = (self.passes, changes, entries) else {
            slots.extend(heap_slots());
            slots.extend(self.slots.keys().copied());
            selected.all = true;
            return selected;
        };
        selected.why[0] = written.len() as u64;
        for entry in entries {
            slots.extend(
                self.by_entry
                    .range((entry, 0)..=(entry, u32::MAX))
                    .map(|&(_, slot)| slot),
            );
        }
        let released = slots.len();
        selected.why[1] = (released - written.len()) as u64;
        if !changes.is_empty() {
            if !measure && self.index.is_none() {
                self.scan(&joined(changes), slots);
                selected.why[2] = (slots.len() - released) as u64;
                return selected;
            }
            let started = Instant::now();
            let changes = joined(changes);
            let search = &mut selected.search;
            search.changes = changes.len();
            if let Some(count) = self.indexed(&changes, slots) {
                search.indexed = true;
                search.candidates = count;
                selected.recheck = Some(changes);
            } else {
                slots.truncate(released);
                self.scan(&changes, slots);
                search.candidates = self.by_watch.len();
            }
            search.slots = slots.len() - released;
            selected.why[2] = search.slots as u64;
            search.ns = started.elapsed().as_nanos() as u64;
        }
        selected
    }
}
