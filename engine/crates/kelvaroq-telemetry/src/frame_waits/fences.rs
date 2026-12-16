// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, PoisonError};

const MOST_WAITING: usize = 4096;

struct Signal {
    fence: usize,
    value: u64,
    at_ns: u64,
}

pub(super) struct Arrivals {
    pub(super) fence: usize,
    pub(super) count: u64,
    pub(super) total_us: u64,
    pub(super) most_us: u64,
}

struct Book {
    waiting: Vec<Signal>,
    arrived: Vec<Arrivals>,
}

static BOOK: Mutex<Book> = Mutex::new(Book { waiting: Vec::new(), arrived: Vec::new() });

pub(super) fn note_signal(fence: usize, value: u64, now_ns: u64) {
    with_book(|book| book.wait_for(Signal { fence, value, at_ns: now_ns }));
}

pub(super) fn note_value(fence: usize, value: u64, now_ns: u64) {
    with_book(|book| book.reach(fence, value, now_ns));
}

pub(super) fn take_arrivals() -> Vec<Arrivals> {
    with_book(|book| std::mem::take(&mut book.arrived))
}

fn with_book<R>(work: impl FnOnce(&mut Book) -> R) -> R {
    work(&mut BOOK.lock().unwrap_or_else(PoisonError::into_inner))
}

impl Book {
    fn wait_for(&mut self, signal: Signal) {
        if self.waiting.len() >= MOST_WAITING {
            self.waiting.clear();
        }
        self.waiting.push(signal);
    }

    fn reach(&mut self, fence: usize, value: u64, now_ns: u64) {
        let reached = |signal: &mut Signal| signal.fence == fence && signal.value <= value;
        for signal in self.waiting.extract_if(.., reached) {
            let delay_us = now_ns.saturating_sub(signal.at_ns) / 1_000;
            arrivals_of(&mut self.arrived, fence).count_one(delay_us);
        }
    }
}

fn arrivals_of(arrived: &mut Vec<Arrivals>, fence: usize) -> &mut Arrivals {
    let index = arrived.iter().position(|arrivals| arrivals.fence == fence).unwrap_or_else(|| {
        arrived.push(Arrivals { fence, count: 0, total_us: 0, most_us: 0 });
        arrived.len() - 1
    });
    &mut arrived[index]
}

impl Arrivals {
    fn count_one(&mut self, delay_us: u64) {
        self.count += 1;
        self.total_us += delay_us;
        self.most_us = self.most_us.max(delay_us);
    }
}
