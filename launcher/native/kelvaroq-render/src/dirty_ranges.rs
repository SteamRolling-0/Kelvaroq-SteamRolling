// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

pub struct DirtyRanges<const LIMIT: usize> {
    ends: BTreeMap<u64, u64>,
}

impl<const LIMIT: usize> DirtyRanges<LIMIT> {
    pub const fn new() -> Self {
        assert!(LIMIT > 0);
        Self {
            ends: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, mut start: u64, mut end: u64) -> bool {
        if start >= end {
            return false;
        }
        if let Some((&left, &left_end)) = self.ends.range(..=start).next_back()
            && left_end >= start
        {
            if left_end >= end {
                return false;
            }
            start = left;
            self.ends.remove(&left);
        }
        while let Some((&right, &right_end)) = self.ends.range(start..=end).next() {
            end = end.max(right_end);
            self.ends.remove(&right);
        }
        if self.ends.len() < LIMIT {
            self.ends.insert(start, end);
            return false;
        }
        let left = self
            .ends
            .range(..start)
            .next_back()
            .map(|(&s, &e)| (s, start - e));
        let right = self
            .ends
            .range(end..)
            .next()
            .map(|(&s, &e)| (s, e, s - end));
        match (left, right) {
            (Some((s, gap)), r) if r.is_none_or(|(_, _, other)| gap <= other) => {
                self.ends.insert(s, end);
            }
            (_, Some((s, e, _))) => {
                self.ends.remove(&s);
                self.ends.insert(start, e);
            }
            _ => unreachable!("a full nonempty map has a neighbour"),
        }
        true
    }

    pub fn into_ranges(self) -> impl ExactSizeIterator<Item = (u64, u64)> {
        self.ends.into_iter()
    }
}

impl<const LIMIT: usize> Default for DirtyRanges<LIMIT> {
    fn default() -> Self {
        Self::new()
    }
}
