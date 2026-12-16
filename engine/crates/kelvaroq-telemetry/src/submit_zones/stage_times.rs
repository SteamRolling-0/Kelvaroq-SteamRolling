// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::cmp::Reverse;
use std::time::Instant;

use super::{RecordZone, SubmitZone};
use crate::counters::{Counters, PerFrame};
use crate::switch::Switch;

const TARGET: &str = "kelvaroq_gpu::host";

type Slot = u8;

const SUBMISSION: Slot = SubmitZone::NAMES.len() as Slot;

const SLOTS: usize = SubmitZone::NAMES.len() + 1;

const _: () = assert!(SLOTS <= 1 << Slot::BITS, "every slot fits a Slot");

const RECORD_SLOTS: usize = RecordZone::NAMES.len();

const RECORD_BATCH: u32 = 64;

static STAGES: Switch = Switch::new("KELVAROQ_SUBMIT_STAGES", |value| value == "1");

static SUMS: Sums = Sums::new();

thread_local! {
    static THREAD: ThreadTimes = const { ThreadTimes::new() };
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct OpenZones {
    place: Option<Slot>,
    stage: Option<Slot>,
}

#[inline]
pub(super) fn to(stage: SubmitZone) {
    if STAGES.is_on() {
        THREAD.with(|times| times.to(&SUMS, slot(stage), Instant::now()));
    }
}

#[inline]
pub(super) fn enter_place(place: SubmitZone) -> Option<OpenZones> {
    enter(slot(place), None)
}

#[inline]
pub(super) fn enter_submission() -> Option<OpenZones> {
    enter(SUBMISSION, Some(slot(SubmitZone::Lock)))
}

pub(super) fn leave(set_aside: OpenZones) {
    THREAD.with(|times| times.leave(&SUMS, set_aside, Instant::now()));
}

#[inline]
pub(super) fn record_start() -> Option<Instant> {
    if !STAGES.is_on() {
        return None;
    }
    let now = Instant::now();
    THREAD.with(|times| times.charge(&SUMS, now));
    Some(now)
}

#[inline]
pub(super) fn record_end(zone: RecordZone, started: Instant) {
    let now = Instant::now();
    THREAD.with(|times| times.record(&SUMS, zone as usize, started, now));
}

pub fn log_stage_times(frames: f64) {
    if !STAGES.is_on() {
        return;
    }
    if let Some(line) = SUMS.line(PerFrame(frames)) {
        tracing::info!(target: TARGET, "{line}");
    }
}

#[inline]
fn enter(place: Slot, stage: Option<Slot>) -> Option<OpenZones> {
    if !STAGES.is_on() {
        return None;
    }
    Some(THREAD.with(|times| times.enter(&SUMS, place, stage, Instant::now())))
}

#[inline]
fn slot(zone: SubmitZone) -> Slot {
    zone as Slot
}

struct Sums {
    time_ns: Counters<SLOTS>,
    calls: Counters<SLOTS>,
    record_ns: Counters<RECORD_SLOTS>,
    record_calls: Counters<RECORD_SLOTS>,
}

impl Sums {
    const fn new() -> Sums {
        Sums {
            time_ns: Counters::new(),
            calls: Counters::new(),
            record_ns: Counters::new(),
            record_calls: Counters::new(),
        }
    }

    fn line(&self, per: PerFrame) -> Option<String> {
        let time_ns = self.time_ns.take_all();
        let calls = self.calls.take_all();
        let record_ns = self.record_ns.take_all();
        let record_calls = self.record_calls.take_all();
        let ms = |ns: u64| per.of(ns) / 1e6;
        let listed = |names: &[&str], ns: &[u64], calls: &[u64]| {
            let mut timed: Vec<usize> = (0..ns.len()).filter(|&slot| ns[slot] > 0).collect();
            timed.sort_by_key(|&slot| Reverse(ns[slot]));
            let zone = |slot: usize| {
                let name = names.get(slot).copied().unwrap_or("submission");
                format!("{name} {:.3} ms ({:.1})", ms(ns[slot]), per.of(calls[slot]))
            };
            timed.into_iter().map(zone).collect::<Vec<String>>()
        };
        let zones = listed(SubmitZone::NAMES, &time_ns, &calls);
        let recorded = listed(RecordZone::NAMES, &record_ns, &record_calls);
        if zones.is_empty() && recorded.is_empty() {
            return None;
        }
        let mut line = format!(
            "the submitting thread's stages per frame over {:.0} frames: {}; in all {:.3} ms",
            per.0,
            if zones.is_empty() {
                "none".to_owned()
            } else {
                zones.join(", ")
            },
            ms(time_ns.iter().sum()),
        );
        if !recorded.is_empty() {
            line.push_str("; on the recording threads, ");
            line.push_str(&recorded.join(", "));
        }
        Some(line)
    }
}

struct ThreadTimes {
    open: Cell<OpenZones>,
    since: Cell<Option<Instant>>,
    held_ns: [Cell<u64>; RECORD_SLOTS],
    held_calls: [Cell<u64>; RECORD_SLOTS],
    held: Cell<u32>,
}

impl ThreadTimes {
    const fn new() -> ThreadTimes {
        let open = OpenZones {
            place: None,
            stage: None,
        };
        ThreadTimes {
            open: Cell::new(open),
            since: Cell::new(None),
            held_ns: [const { Cell::new(0) }; RECORD_SLOTS],
            held_calls: [const { Cell::new(0) }; RECORD_SLOTS],
            held: Cell::new(0),
        }
    }

    fn record(&self, sums: &Sums, slot: usize, started: Instant, now: Instant) {
        let spent = now.saturating_duration_since(started).as_nanos() as u64;
        self.held_ns[slot].set(self.held_ns[slot].get() + spent);
        self.held_calls[slot].set(self.held_calls[slot].get() + 1);
        self.since.set(Some(now));
        self.held.set(self.held.get() + 1);
        if self.held.get() >= RECORD_BATCH {
            self.hand_on(sums);
        }
    }

    fn hand_on(&self, sums: &Sums) {
        self.held.set(0);
        for slot in 0..RECORD_SLOTS {
            let (ns, calls) = (
                self.held_ns[slot].replace(0),
                self.held_calls[slot].replace(0),
            );
            if calls > 0 {
                sums.record_ns.add(slot, ns);
                sums.record_calls.add(slot, calls);
            }
        }
    }

    fn charge(&self, sums: &Sums, now: Instant) {
        let OpenZones { place, stage } = self.open.get();
        if let (Some(slot), Some(since)) = (stage.or(place), self.since.get()) {
            let spent = now.saturating_duration_since(since);
            sums.time_ns.add(usize::from(slot), spent.as_nanos() as u64);
        }
        self.since.set(Some(now));
    }

    fn to(&self, sums: &Sums, stage: Slot, now: Instant) {
        self.charge(sums, now);
        self.open.set(OpenZones {
            stage: Some(stage),
            ..self.open.get()
        });
        sums.calls.add(usize::from(stage), 1);
    }

    fn enter(&self, sums: &Sums, place: Slot, stage: Option<Slot>, now: Instant) -> OpenZones {
        self.charge(sums, now);
        sums.calls.add(usize::from(place), 1);
        if let Some(stage) = stage {
            sums.calls.add(usize::from(stage), 1);
        }
        self.open.replace(OpenZones {
            place: Some(place),
            stage,
        })
    }

    fn leave(&self, sums: &Sums, set_aside: OpenZones, now: Instant) {
        self.charge(sums, now);
        self.open.set(set_aside);
    }
}
