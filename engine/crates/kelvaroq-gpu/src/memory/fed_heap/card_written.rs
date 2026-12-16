// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

type Ranges = Arc<[(usize, usize)]>;

pub(super) struct Published {
    ranges: RwLock<Option<Ranges>>,
    generation: AtomicU64,
}

pub(super) static PUBLISHED: Published = Published::new();

thread_local! {
    static LOOKED: RefCell<Look> = const { RefCell::new(Look::NONE) };
}

struct Look {
    owner: usize,
    generation: u64,
    ranges: Option<Ranges>,
}

impl Look {
    const NONE: Look = Look { owner: 0, generation: 0, ranges: None };
}

impl Published {
    const fn new() -> Published {
        Published { ranges: RwLock::new(None), generation: AtomicU64::new(0) }
    }

    pub(super) fn publish(&self, before: &[(usize, usize)], now: &[(usize, usize)]) {
        let both: Ranges = joined(before, now).into();
        *self.ranges.write().unwrap_or_else(PoisonError::into_inner) = Some(both);
        self.generation.fetch_add(1, Ordering::Release);
    }

    pub(super) fn may_hold(&self, at: u64, len: u64) -> bool {
        LOOKED.with_borrow_mut(|look| self.looked(look, at, len))
    }

    fn looked(&self, look: &mut Look, at: u64, len: u64) -> bool {
        if len == 0 {
            return false;
        }
        let owner = std::ptr::from_ref(self) as usize;
        let generation = self.generation.load(Ordering::Acquire);
        if look.owner != owner || look.generation != generation {
            look.ranges = self.ranges.read().unwrap_or_else(PoisonError::into_inner).clone();
            (look.owner, look.generation) = (owner, generation);
        }
        let (from, to) = (at as usize, at.saturating_add(len) as usize);
        look.ranges.as_deref().is_none_or(|ranges| meets(ranges, from, to))
    }
}

fn meets(ranges: &[(usize, usize)], from: usize, to: usize) -> bool {
    let first = ranges.partition_point(|&(_, end)| end <= from);
    ranges.get(first).is_some_and(|&(start, _)| start < to)
}

fn joined(a: &[(usize, usize)], b: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = a.iter().chain(b).copied().filter(|&(from, to)| from < to).collect();
    all.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(all.len());
    for (from, to) in all {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}
