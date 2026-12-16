// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::host::behind_flights::touches;
use crate::submission::record_lean::{self, Count};

pub(super) fn written_meets(written: &[(usize, usize)], from: usize, to: usize) -> bool {
    touches(written, from, to)
}

pub(super) fn copies_only(
    by_copy: &[(usize, usize, usize)],
    owner: usize,
    from: usize,
    to: usize,
) -> bool {
    by_copy
        .iter()
        .filter(|&&(_, a, b)| a < to && from < b)
        .all(|&(o, _, _)| o == owner)
}

const PUBLISHED: usize = 32;

const PUBLISHED_TRIES: usize = 4;

pub(super) struct Published {
    seq: AtomicU64,
    written_len: AtomicUsize,
    written: [[AtomicUsize; 2]; PUBLISHED],
    copies_len: AtomicUsize,
    copies: [[AtomicUsize; 3]; PUBLISHED],
    written_bounds: [AtomicUsize; 2],
    copies_bounds: [AtomicUsize; 2],
}

impl Published {
    pub(super) const fn new() -> Published {
        Published {
            seq: AtomicU64::new(0),
            written_len: AtomicUsize::new(0),
            written: [const { [const { AtomicUsize::new(0) }; 2] }; PUBLISHED],
            copies_len: AtomicUsize::new(0),
            copies: [const { [const { AtomicUsize::new(0) }; 3] }; PUBLISHED],
            written_bounds: [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)],
            copies_bounds: [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)],
        }
    }

    pub(super) fn publish(&self, written: &[(usize, usize)], by_copy: &[(usize, usize, usize)]) {
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        let bounds = |ranges: &mut dyn Iterator<Item = (usize, usize)>| {
            ranges.fold((usize::MAX, 0), |(low, high), (a, b)| {
                (low.min(a), high.max(b))
            })
        };
        let (low, high) = bounds(&mut written.iter().copied());
        self.written_bounds[0].store(low, Ordering::Relaxed);
        self.written_bounds[1].store(high, Ordering::Relaxed);
        let (low, high) = bounds(&mut by_copy.iter().map(|&(_, a, b)| (a, b)));
        self.copies_bounds[0].store(low, Ordering::Relaxed);
        self.copies_bounds[1].store(high, Ordering::Relaxed);
        if written.len() <= PUBLISHED {
            for (cell, &(a, b)) in self.written.iter().zip(written) {
                cell[0].store(a, Ordering::Relaxed);
                cell[1].store(b, Ordering::Relaxed);
            }
            self.written_len.store(written.len(), Ordering::Relaxed);
        } else {
            self.written_len.store(usize::MAX, Ordering::Relaxed);
        }
        if by_copy.len() <= PUBLISHED {
            for (cell, &(o, a, b)) in self.copies.iter().zip(by_copy) {
                cell[0].store(o, Ordering::Relaxed);
                cell[1].store(a, Ordering::Relaxed);
                cell[2].store(b, Ordering::Relaxed);
            }
            self.copies_len.store(by_copy.len(), Ordering::Relaxed);
        } else {
            self.copies_len.store(usize::MAX, Ordering::Relaxed);
        }
        self.seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    fn consistent<T>(&self, mut read: impl FnMut() -> T) -> Option<T> {
        for _ in 0..PUBLISHED_TRIES {
            let before = self.seq.load(Ordering::Acquire);
            if before & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let copy = read();
            std::sync::atomic::fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == before {
                return Some(copy);
            }
        }
        None
    }

    pub(super) fn written_meets(&self, from: usize, to: usize) -> Option<bool> {
        let mut ranges = [(0usize, 0usize); PUBLISHED];
        let (low, high, len) = self.consistent(|| {
            let (low, high) = (
                self.written_bounds[0].load(Ordering::Relaxed),
                self.written_bounds[1].load(Ordering::Relaxed),
            );
            let len = self.written_len.load(Ordering::Relaxed);
            if to > low && from < high && len <= PUBLISHED {
                for (range, cell) in ranges.iter_mut().zip(&self.written).take(len) {
                    *range = (
                        cell[0].load(Ordering::Relaxed),
                        cell[1].load(Ordering::Relaxed),
                    );
                }
            }
            (low, high, len)
        })?;
        if to <= low || from >= high {
            return Some(false);
        }
        (len <= PUBLISHED).then(|| written_meets(&ranges[..len], from, to))
    }

    pub(super) fn copies_only(&self, owner: usize, from: usize, to: usize) -> Option<bool> {
        let mut ranges = [(0usize, 0usize, 0usize); PUBLISHED];
        let (low, high, len) = self.consistent(|| {
            let (low, high) = (
                self.copies_bounds[0].load(Ordering::Relaxed),
                self.copies_bounds[1].load(Ordering::Relaxed),
            );
            let len = self.copies_len.load(Ordering::Relaxed);
            if to > low && from < high && len <= PUBLISHED {
                for (range, cell) in ranges.iter_mut().zip(&self.copies).take(len) {
                    *range = (
                        cell[0].load(Ordering::Relaxed),
                        cell[1].load(Ordering::Relaxed),
                        cell[2].load(Ordering::Relaxed),
                    );
                }
            }
            (low, high, len)
        })?;
        if to <= low || from >= high {
            return Some(true);
        }
        (len <= PUBLISHED).then(|| copies_only(&ranges[..len], owner, from, to))
    }
}

pub(super) fn counted(answer: Option<bool>) -> Option<bool> {
    let by = if answer.is_some() {
        Count::FlightsFree
    } else {
        Count::FlightsLocked
    };
    record_lean::count(by, 1);
    answer
}
