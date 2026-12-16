// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::host::copy_queue) struct Region {
    pub(in crate::host::copy_queue) to: u32,
    pub(in crate::host::copy_queue) from: u32,
    pub(in crate::host::copy_queue) at: u64,
    pub(in crate::host::copy_queue) offset: u64,
    pub(in crate::host::copy_queue) len: u64,
}

fn intersects(a: u64, n: u64, b: u64, m: u64) -> bool {
    a < b.saturating_add(m) && b < a.saturating_add(n)
}

impl Region {
    fn depends_on(self, prior: Self) -> bool {
        (self.to == prior.to && intersects(self.at, self.len, prior.at, prior.len))
            || (self.from == prior.to && intersects(self.offset, self.len, prior.at, prior.len))
            || (self.to == prior.from && intersects(self.at, self.len, prior.offset, prior.len))
    }
}

#[derive(Default, Clone, Copy)]
struct Ends {
    read: u64,
    written: u64,
}

#[derive(Default)]
pub(super) struct Planner {
    ends: Vec<Ends>,
}

impl Planner {
    pub(super) fn visit(
        &mut self,
        regions: &[Region],
        buffers: usize,
        limit: usize,
        mut emit: impl FnMut(&[Region], bool),
    ) {
        debug_assert!(limit > 0);
        self.ends.clear();
        self.ends.resize(buffers, Ends::default());
        let (mut since, mut first, mut barrier) = (0, 0, false);
        for (i, &r) in regions.iter().enumerate() {
            let (src, dst) = (r.from as usize, r.to as usize);
            let d = self.ends[dst];
            let possible = r.at < d.written.max(d.read) || r.offset < self.ends[src].written;
            let dependency = possible && regions[since..i].iter().rev().any(|&p| r.depends_on(p));
            if dependency || i - first == limit {
                emit(&regions[first..i], barrier);
                first = i;
                barrier = dependency;
                if dependency {
                    since = i;
                }
            }
            self.ends[dst].written = d.written.max(r.at.saturating_add(r.len));
            self.ends[src].read = self.ends[src].read.max(r.offset.saturating_add(r.len));
        }
        if first < regions.len() {
            emit(&regions[first..], barrier);
        }
    }
}
