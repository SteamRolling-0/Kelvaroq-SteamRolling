// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::RangeInclusive;
use std::sync::OnceLock;
use std::time::Instant;

use crate::host::{FastMap, FastSet};

use super::watch_stats::Upkeep;

pub(super) type Watch = (u64, u64);
pub(super) const PAGE: u64 = crate::memory::watch::PAGE as u64;

const ALWAYS: u64 = u64::MAX;
const MAX_PAGES: u64 = 16;
const MAX_REFS: usize = 1 << 18;
const MAX_PROBES: u64 = 4096;
const MAX_CAPACITY_BYTES: usize = 32 << 20;

pub(super) fn requested(value: Option<&std::ffi::OsStr>) -> bool {
    value == Some(std::ffi::OsStr::new("1"))
}

fn use_index(value: Option<&std::ffi::OsStr>, stand: bool) -> bool {
    value.map_or(stand, |_| requested(value))
}

pub(crate) fn heap_watch_index() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = use_index(
            std::env::var_os("KELVAROQ_HEAP_WATCH_INDEX").as_deref(),
            super::super::stand_enabled(),
        );
        tracing::info!(on, "heap watch index");
        on
    })
}

#[cfg(test)]
#[test]
fn record_stand_respects_an_explicit_index_policy() {
    use std::ffi::OsStr;
    for stand in [false, true] {
        assert_eq!(use_index(None, stand), stand);
        assert!(!use_index(Some(OsStr::new("0")), stand));
        assert!(!use_index(Some(OsStr::new("1 ")), stand));
        assert!(use_index(Some(OsStr::new("1")), stand));
    }
}

fn pages((start, end): Watch) -> Option<RangeInclusive<u64>> {
    (start < end).then(|| start / PAGE..=(end - 1) / PAGE)
}

fn buckets(watch: Watch) -> RangeInclusive<u64> {
    match pages(watch) {
        Some(range) if range.end() - range.start() < MAX_PAGES => range,
        _ => ALWAYS..=ALWAYS,
    }
}

pub(super) struct Index {
    by_page: FastMap<u64, FastSet<Watch>>,
    scratch: Vec<Watch>,
    ranges: usize,
    refs: usize,
    capacity: usize,
    limit: usize,
}

impl Index {
    pub(super) fn new() -> Self {
        Self {
            by_page: FastMap::default(),
            scratch: Vec::new(),
            ranges: 0,
            refs: 0,
            capacity: 0,
            limit: MAX_REFS,
        }
    }

    #[cfg(test)]
    pub(super) fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            ..Self::new()
        }
    }

    fn capacity_bytes(&self) -> usize {
        self.by_page.capacity() * size_of::<(u64, FastSet<Watch>)>()
            + (self.capacity + self.scratch.capacity()) * size_of::<Watch>()
    }

    pub(super) fn sample(&self, upkeep: &mut Upkeep) {
        upkeep.peak_refs = upkeep.peak_refs.max(self.refs);
        upkeep.peak_bytes = upkeep.peak_bytes.max(self.capacity_bytes());
    }

    fn insert(&mut self, watch: Watch) -> Option<()> {
        let range = buckets(watch);
        let count = (range.end() - range.start() + 1) as usize;
        if count > self.limit - self.refs {
            return None;
        }
        for page in range {
            self.by_page.try_reserve(1).ok()?;
            let at = self.by_page.entry(page).or_default();
            let before = at.capacity();
            at.try_reserve(1).ok()?;
            if !at.insert(watch) {
                return None;
            }
            self.refs += 1;
            self.capacity = self.capacity - before + at.capacity();
            if self.capacity_bytes() > MAX_CAPACITY_BYTES {
                return None;
            }
        }
        self.ranges += 1;
        Some(())
    }

    fn remove(&mut self, watch: Watch) -> Option<()> {
        for page in buckets(watch) {
            let at = self.by_page.get_mut(&page)?;
            let before = at.capacity();
            if !at.remove(&watch) {
                return None;
            }
            self.capacity -= before;
            if at.is_empty() {
                self.by_page.remove(&page);
            } else {
                self.capacity += at.capacity();
            }
            self.refs -= 1;
        }
        self.ranges -= 1;
        Some(())
    }

    #[inline]
    pub(super) fn maintain(index: &mut Option<Self>, upkeep: &mut Upkeep, watch: Watch, add: bool) {
        let Some(active) = index.as_mut() else { return };
        let started = Instant::now();
        let ok = if add {
            active.insert(watch)
        } else {
            active.remove(watch)
        };
        active.sample(upkeep);
        if ok.is_none() {
            *index = None;
            upkeep.failed = true;
        }
        upkeep.edits += 1;
        upkeep.ns += started.elapsed().as_nanos() as u64;
    }

    pub(super) fn candidates(&mut self, joined: &[Watch], distinct: usize) -> Option<&[Watch]> {
        if self.ranges != distinct {
            return None;
        }
        let budget = (distinct / 4).clamp(64, MAX_REFS / 4);
        let table_bytes = self.capacity_bytes() - self.scratch.capacity() * size_of::<Watch>();
        self.scratch.clear();
        let mut gather = |page| {
            if let Some(at) = self.by_page.get(&page) {
                if self.scratch.len() + at.len() > budget {
                    return None;
                }
                self.scratch.try_reserve(at.len()).ok()?;
                if table_bytes + self.scratch.capacity() * size_of::<Watch>() > MAX_CAPACITY_BYTES {
                    self.scratch = Vec::new();
                    return None;
                }
                self.scratch.extend(at.iter().copied());
            }
            Some(())
        };
        gather(ALWAYS)?;
        let mut next = 0;
        let mut left = MAX_PROBES.min(budget as u64);
        for &change in joined {
            let range = pages(change)?;
            let first = next.max(*range.start());
            let last = *range.end();
            if first > last {
                continue;
            }
            left = left.checked_sub(last - first + 1)?;
            for page in first..=last {
                gather(page)?;
            }
            next = last + 1;
        }
        self.scratch.sort_unstable();
        self.scratch.dedup();
        Some(&self.scratch)
    }
}
