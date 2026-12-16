// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(crate) const SMALL_REQUEST: u64 = 256 << 10;
pub(crate) const RESERVE: u64 = 128 << 20;

pub(crate) const CLASSES: usize = 4;
const CLASS_TOPS: [u64; CLASSES - 1] = [64 << 10, SMALL_REQUEST, 4 << 20];
const CLASS_NAMES: [&str; CLASSES] = ["<= 64 KiB", "<= 256 KiB", "<= 4 MiB", "> 4 MiB"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Refusal {
    Budget = 0,
    Commit = 1,
    Room = 2,
}
const REASONS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Lowered {
    pub(crate) set: u64,
    pub(crate) own: u64,
}

static LOWERED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn set_lowered(lowered: Lowered) {
    LOWERED[0].store(lowered.set, Relaxed);
    LOWERED[1].store(lowered.own, Relaxed);
}

pub(crate) fn lowered() -> Lowered {
    Lowered {
        set: LOWERED[0].load(Relaxed),
        own: LOWERED[1].load(Relaxed),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Under {
    pub(crate) lowered: Lowered,
    pub(crate) sized: u64,
    pub(crate) pressed: bool,
    pub(crate) emergency: bool,
    pub(crate) any: bool,
}

pub(crate) fn ceiling(bytes: u64, budget: u64, under: Under) -> u64 {
    if bytes > SMALL_REQUEST {
        return budget;
    }
    let (open, own) = if under.any {
        (!under.emergency && under.sized > budget, under.sized)
    } else {
        let l = under.lowered;
        (
            !under.pressed && l.set != 0 && budget == l.set && l.own > budget,
            l.own,
        )
    };
    if open {
        budget.saturating_add(RESERVE).min(own)
    } else {
        budget
    }
}

pub(crate) fn class(bytes: u64) -> usize {
    CLASS_TOPS
        .iter()
        .position(|&top| bytes <= top)
        .unwrap_or(CLASSES - 1)
}

static REFUSED: [[AtomicU64; CLASSES]; REASONS] =
    [const { [const { AtomicU64::new(0) }; CLASSES] }; REASONS];
static RESERVED: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static LAST: Cell<u8> = const { Cell::new(u8::MAX) };
}

pub(crate) fn refused(why: Refusal, bytes: u64) {
    REFUSED[why as usize][class(bytes)].fetch_add(1, Relaxed);
    LAST.set(why as u8);
}

pub(crate) fn forget_last() {
    LAST.set(u8::MAX);
}

pub(crate) fn last_was_budget() -> bool {
    LAST.get() == Refusal::Budget as u8
}

pub(crate) fn served_by_reserve() {
    RESERVED.fetch_add(1, Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Counts {
    pub(crate) refused: [[u64; CLASSES]; REASONS],
    pub(crate) reserved: u64,
}

impl Counts {
    const ZERO: Counts = Counts {
        refused: [[0; CLASSES]; REASONS],
        reserved: 0,
    };

    pub(crate) fn since(&self, earlier: &Counts) -> Counts {
        Counts {
            refused: std::array::from_fn(|r| {
                std::array::from_fn(|c| self.refused[r][c].wrapping_sub(earlier.refused[r][c]))
            }),
            reserved: self.reserved.wrapping_sub(earlier.reserved),
        }
    }

    pub(crate) fn of(&self, why: Refusal) -> [u64; CLASSES] {
        self.refused[why as usize]
    }

    pub(crate) fn said(&self) -> String {
        let each = |why: Refusal| {
            self.of(why)
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join("/")
        };
        format!(
            "refused by request size ({}): for the budget {}, by the commit margin {}, for room in \
             the arena {}; handed out past the budget within the small requests' reserve {}",
            CLASS_NAMES.join(", "),
            each(Refusal::Budget),
            each(Refusal::Commit),
            each(Refusal::Room),
            self.reserved
        )
    }
}

pub(crate) fn counts() -> Counts {
    Counts {
        refused: std::array::from_fn(|r| std::array::from_fn(|c| REFUSED[r][c].load(Relaxed))),
        reserved: RESERVED.load(Relaxed),
    }
}

#[cfg(test)]
pub(crate) static COUNTING: Mutex<()> = Mutex::new(());

pub(crate) struct Since(Mutex<Counts>);

impl Since {
    pub(crate) const fn new() -> Since {
        Since(Mutex::new(Counts::ZERO))
    }

    pub(crate) fn take(&self) -> Counts {
        let now = counts();
        let mut last = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let since = now.since(&last);
        *last = now;
        since
    }
}
