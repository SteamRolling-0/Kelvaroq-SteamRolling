// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BinaryHeap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) to: usize,
    pub(crate) at: u64,
    pub(crate) from: usize,
    pub(crate) offset: u64,
    pub(crate) len: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) copy: u32,
    pub(crate) skip: u64,
    pub(crate) len: u64,
}

#[derive(Clone, Copy)]
struct End {
    to: usize,
    at: u64,
    copy: u32,
    begins: bool,
}

pub(crate) struct Planner {
    ends: Vec<End>,
    open: BinaryHeap<u32>,
    live: Vec<bool>,
}

const KEPT_ENDS: usize = 1 << 16;

impl Planner {
    pub(crate) const fn new() -> Planner {
        Planner { ends: Vec::new(), open: BinaryHeap::new(), live: Vec::new() }
    }

    pub(crate) fn plan(&mut self, places: &[Place], out: &mut Vec<Piece>) {
        out.clear();
        self.ends.clear();
        for (i, p) in places.iter().enumerate() {
            if p.len == 0 {
                continue;
            }
            let copy = i as u32;
            self.ends.push(End { to: p.to, at: p.at, copy, begins: true });
            self.ends.push(End { to: p.to, at: p.at.saturating_add(p.len), copy, begins: false });
        }
        self.ends.sort_unstable_by_key(|e| (e.to, e.at));
        self.live.clear();
        self.live.resize(places.len(), false);
        self.open.clear();
        let mut i = 0;
        while i < self.ends.len() {
            let (to, at) = (self.ends[i].to, self.ends[i].at);
            while let Some(&e) = self.ends.get(i)
                && e.to == to
                && e.at == at
            {
                self.live[e.copy as usize] = e.begins;
                if e.begins {
                    self.open.push(e.copy);
                }
                i += 1;
            }
            while let Some(&top) = self.open.peek()
                && !self.live[top as usize]
            {
                self.open.pop();
            }
            if let (Some(&top), Some(next)) = (self.open.peek(), self.ends.get(i)) {
                debug_assert!(next.to == to && next.at > at);
                add(out, places, top, at, next.at);
            }
        }
        if self.ends.capacity() > KEPT_ENDS {
            self.ends = Vec::new();
            self.open = BinaryHeap::new();
            self.live = Vec::new();
        }
    }
}

impl Default for Planner {
    fn default() -> Self {
        Planner::new()
    }
}

fn add(out: &mut Vec<Piece>, places: &[Place], copy: u32, from: u64, to: u64) {
    let p = &places[copy as usize];
    let skip = from - p.at;
    if let Some(last) = out.last_mut() {
        let q = &places[last.copy as usize];
        let reach = last.skip + last.len;
        if q.to == p.to && q.from == p.from && q.at + reach == from && q.offset + reach == p.offset + skip {
            last.len += to - from;
            return;
        }
    }
    out.push(Piece { copy, skip, len: to - from });
}

#[derive(Default)]
struct RangeSet(std::collections::BTreeMap<u64, u64>);

impl RangeSet {
    fn covers(&self, from: u64, to: u64) -> bool {
        self.0.range(..=from).next_back().is_some_and(|(_, &end)| end >= to)
    }

    fn meets(&self, from: u64, to: u64) -> bool {
        self.0.range(..to).next_back().is_some_and(|(_, &end)| end > from)
    }

    fn add(&mut self, mut from: u64, mut to: u64) {
        if let Some((&a, &b)) = self.0.range(..=from).next_back()
            && b >= from
        {
            from = a;
            to = to.max(b);
        }
        let inside: Vec<u64> = self.0.range(from..=to).map(|(&a, _)| a).collect();
        for a in inside {
            if let Some(b) = self.0.remove(&a) {
                to = to.max(b);
            }
        }
        self.0.insert(from, to);
    }
}

pub(crate) fn runs(copies: &[(usize, u64, u64)]) -> Vec<Vec<usize>> {
    let mut later: HashMap<usize, RangeSet> = HashMap::new();
    let mut kept = vec![false; copies.len()];
    for (i, &(to, at, len)) in copies.iter().enumerate().rev() {
        let later = later.entry(to).or_default();
        if !later.covers(at, at + len) {
            kept[i] = true;
            later.add(at, at + len);
        }
    }
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut run: HashMap<usize, RangeSet> = HashMap::new();
    for (i, &(to, at, len)) in copies.iter().enumerate().filter(|(i, _)| kept[*i]) {
        if runs.is_empty() || run.get(&to).is_some_and(|s| s.meets(at, at + len)) {
            runs.push(Vec::new());
            run.clear();
        }
        run.entry(to).or_default().add(at, at + len);
        if let Some(last) = runs.last_mut() {
            last.push(i);
        }
    }
    runs
}
