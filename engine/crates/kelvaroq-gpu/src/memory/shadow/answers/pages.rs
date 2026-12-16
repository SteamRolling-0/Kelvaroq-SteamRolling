// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::ops::{Bound, Range};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use super::super::{Cause, Entry};

const SHIFT: u32 = 16;
const LIMIT: u64 = 1 << 48;
const BLOCK: usize = 1024;
type Leaf = OnceLock<Box<[AtomicU64]>>;
type Branch = OnceLock<Box<[Leaf]>>;
type Key = (u64, usize);

pub(in crate::memory::shadow) struct Pages(OnceLock<Box<[Branch]>>);

fn array<T: Default>(count: usize) -> Box<[T]> {
    std::iter::repeat_with(T::default).take(count).collect()
}

impl Pages {
    pub(super) const fn new() -> Self {
        Self(OnceLock::new())
    }

    fn counter(&self, page: u64) -> &AtomicU64 {
        let page = page as usize;
        let root = self.0.get_or_init(|| array(4096));
        let branch = root[page >> 20].get_or_init(|| array(BLOCK));
        let leaf = branch[(page >> 10) % BLOCK].get_or_init(|| array(BLOCK));
        &leaf[page % BLOCK]
    }

    pub(super) fn sample(&self, start: u64, address: u64) -> Option<Sample<'_>> {
        if start > address || address >= LIMIT {
            return None;
        }
        let first = Stamp::new(self.counter(start >> SHIFT))?;
        let local = if start >> SHIFT == address >> SHIFT {
            None
        } else {
            Some(Stamp::new(self.counter(address >> SHIFT))?)
        };
        Some(Sample { first, local })
    }

    pub(in crate::memory::shadow) fn edit<C>(
        &self,
        map: &BTreeMap<Key, Entry<C>>,
        key: Key,
        end: u64,
        cause: Cause,
    ) -> Edit<'_> {
        let mut spans = Vec::new();
        let mut cover = |start: u64, end: u64| {
            if start < LIMIT {
                let last = end.max(start + 1).min(LIMIT) - 1;
                spans.push((start >> SHIFT)..((last >> SHIFT) + 1));
            }
        };
        let mut below = map.range(..key).rev();
        if let Some((prev, entry)) = below.next() {
            cover(prev.0, entry.end);
        }
        if let Some((next, entry)) = map.range((Bound::Excluded(key), Bound::Unbounded)).next() {
            cover(next.0, entry.end);
        }
        let old = map.get(&key);
        cover(key.0, old.map_or(end, |entry| entry.end.max(end)));
        if matches!(cause, Cause::Register) && old.is_none() {
            for (prev, _) in below.take(63) {
                cover(prev.0, prev.0);
            }
        }
        spans.sort_unstable_by_key(|r| r.start);
        let mut merged = 0;
        for i in 0..spans.len() {
            if merged > 0 && spans[i].start <= spans[merged - 1].end {
                spans[merged - 1].end = spans[merged - 1].end.max(spans[i].end);
            } else {
                spans[merged] = spans[i].clone();
                merged += 1;
            }
        }
        spans.truncate(merged);
        let edit = Edit { pages: self, spans };
        edit.visit(|counter| {
            if counter.load(Ordering::Relaxed) != u64::MAX {
                counter.fetch_add(1, Ordering::AcqRel);
            }
        });
        edit
    }
}

pub(in crate::memory::shadow) struct Edit<'a> {
    pages: &'a Pages,
    spans: Vec<Range<u64>>,
}

impl Edit<'_> {
    fn visit(&self, mut f: impl FnMut(&AtomicU64)) {
        let Some(root) = self.pages.0.get() else {
            return;
        };
        for span in &self.spans {
            let mut page = span.start as usize;
            let end = span.end as usize;
            while page < end {
                let Some(branch) = root[page >> 20].get() else {
                    page = ((page >> 20) + 1) << 20;
                    continue;
                };
                let limit = end.min(((page >> 10) + 1) << 10);
                if let Some(leaf) = branch[(page >> 10) % BLOCK].get() {
                    let offset = page % BLOCK;
                    for counter in &leaf[offset..offset + (limit - page)] {
                        f(counter);
                    }
                }
                page = limit;
            }
        }
    }
}

impl Drop for Edit<'_> {
    fn drop(&mut self) {
        self.visit(|counter| {
            if counter.load(Ordering::Relaxed) != u64::MAX {
                counter.fetch_add(1, Ordering::Release);
            }
        });
    }
}

struct Stamp<'a> {
    counter: &'a AtomicU64,
    saved: u64,
}

impl<'a> Stamp<'a> {
    fn new(counter: &'a AtomicU64) -> Option<Self> {
        let saved = counter.load(Ordering::Acquire);
        (saved & 1 == 0).then_some(Self { counter, saved })
    }

    fn unchanged(&self) -> bool {
        self.counter.load(Ordering::Acquire) == self.saved
    }
}

pub(super) struct Sample<'a> {
    first: Stamp<'a>,
    local: Option<Stamp<'a>>,
}

impl Sample<'_> {
    pub(super) fn valid(&self) -> bool {
        self.first.unchanged() && self.local.as_ref().is_none_or(Stamp::unchanged)
    }
}
