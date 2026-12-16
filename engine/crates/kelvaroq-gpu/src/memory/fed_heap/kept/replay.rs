// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::Mutex;

use super::{Kept, Range, Span, Write, put, write_from};

#[derive(Default)]
pub(in crate::memory::fed_heap) struct Replay {
    bytes: Vec<u8>,
    writes: Vec<Write>,
    ranges: Vec<Range>,
    order: Vec<u32>,
    gaps: Vec<u8>,
}

static SPARE: Mutex<Vec<Replay>> = Mutex::new(Vec::new());

pub(in crate::memory::fed_heap) fn capture(
    kept: &mut Kept,
    mut read: impl FnMut(u64, &mut [u8]),
    mut push: impl FnMut(Span),
) -> Replay {
    assert_eq!(kept.borrowed, 0);
    let mut job = SPARE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pop()
        .unwrap_or_default();
    std::mem::swap(&mut job.bytes, &mut kept.bytes);
    std::mem::swap(&mut job.writes, &mut kept.writes);
    std::mem::swap(&mut job.ranges, &mut kept.ranges);
    std::mem::swap(&mut job.order, &mut kept.order);
    kept.clear();
    for r in &job.ranges {
        let mut reach = r.start;
        for &id in &job.order[r.first..r.first + r.count] {
            let w = job.writes[id as usize];
            if w.at > reach {
                let from = job.gaps.len();
                job.gaps.resize(from + (w.at - reach) as usize, 0);
                read(reach, &mut job.gaps[from..]);
            }
            reach = reach.max(w.end());
        }
        push(Span {
            at: r.start,
            offset: r.offset,
            len: r.end - r.start,
        });
    }
    job
}

impl Replay {
    pub(in crate::memory::fed_heap) fn holes(&self) -> u64 {
        self.gaps.len() as u64
    }

    pub(in crate::memory::fed_heap) fn write(mut self, into: &mut [u8]) {
        let cursor = Cell::new(0);
        let read = write_from(
            &self.ranges,
            &mut self.order,
            into,
            &self.writes,
            &|_, dst| {
                let from = cursor.get();
                let end = from + dst.len();
                dst.copy_from_slice(&self.gaps[from..end]);
                cursor.set(end);
            },
            |w, start, dst| put(w, &self.bytes, start, dst),
        );
        assert_eq!(read, self.holes());
        self.gaps.clear();
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        if spare.len() < 2 {
            spare.push(self);
        }
    }
}
