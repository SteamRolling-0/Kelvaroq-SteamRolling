// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::{AcqRel, Acquire};

use super::{CLOCK, MARKS};
use crate::counters::Counters;

const TRACKED: usize = 256;
const FURTHER: usize = TRACKED;
const PLACE_SLOTS: usize = TRACKED + 1;
const LOOP_GAP_NS: u64 = 100_000;

static OWNERS: [AtomicUsize; TRACKED] = [const { AtomicUsize::new(0) }; TRACKED];

static CALLS: Counters<PLACE_SLOTS> = Counters::new();
static ASLEEP_NS: Counters<PLACE_SLOTS> = Counters::new();
static BETWEEN_NS: Counters<PLACE_SLOTS> = Counters::new();
static MOST_MS: Counters<PLACE_SLOTS> = Counters::new();

pub(super) enum Spot {
    Image(usize),
    Below,
    Further,
}

pub(super) struct PlaceSums {
    pub(super) spot: Spot,
    pub(super) calls: u64,
    pub(super) asleep_ns: u64,
    pub(super) between_ns: u64,
    pub(super) most_ms: u64,
}

impl PlaceSums {
    pub(super) fn weight_ns(&self) -> u64 {
        self.asleep_ns + self.between_ns
    }
}

pub(super) fn time_sleep(place: usize, asked_ms: u32, guest_sleep: impl FnOnce()) {
    let key = place.wrapping_add(1);
    let slot = slot_of(key);
    let began = CLOCK.now();
    if let Some(gap) = loop_gap(key, began) {
        BETWEEN_NS.add(slot, gap);
    }
    guest_sleep();
    let returned = CLOCK.now();
    CALLS.add(slot, 1);
    ASLEEP_NS.add(slot, returned.saturating_sub(began));
    MOST_MS.raise(slot, u64::from(asked_ms));
    MARKS.with(|marks| marks.last_sleep.set(Some((key, returned))));
}

pub(super) fn take_places() -> Vec<PlaceSums> {
    let calls = CALLS.take_all();
    let asleep_ns = ASLEEP_NS.take_all();
    let between_ns = BETWEEN_NS.take_all();
    let most_ms = MOST_MS.take_all();
    (0..PLACE_SLOTS)
        .filter(|&slot| calls[slot] > 0)
        .map(|slot| PlaceSums {
            spot: spot_of(slot),
            calls: calls[slot],
            asleep_ns: asleep_ns[slot],
            between_ns: between_ns[slot],
            most_ms: most_ms[slot],
        })
        .collect()
}

fn loop_gap(key: usize, began: u64) -> Option<u64> {
    let (last_key, returned) = MARKS.with(|marks| marks.last_sleep.get())?;
    let gap = began.saturating_sub(returned);
    (last_key == key && gap < LOOP_GAP_NS).then_some(gap)
}

fn slot_of(key: usize) -> usize {
    if key == 0 {
        return FURTHER;
    }
    OWNERS.iter().position(|owner| owns_or_claims(owner, key)).unwrap_or(FURTHER)
}

fn owns_or_claims(owner: &AtomicUsize, key: usize) -> bool {
    match owner.load(Acquire) {
        0 => match owner.compare_exchange(0, key, AcqRel, Acquire) {
            Ok(_) => true,
            Err(taken_by) => taken_by == key,
        },
        held => held == key,
    }
}

fn spot_of(slot: usize) -> Spot {
    match OWNERS.get(slot).map_or(0, |owner| owner.load(Acquire)) {
        0 => Spot::Further,
        1 => Spot::Below,
        key => Spot::Image(key - 1),
    }
}
