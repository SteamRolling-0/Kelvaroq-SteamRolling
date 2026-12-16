// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod fences;
mod places;
mod report;

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use crate::counters::{Counters, Spread};
use crate::switch::Switch;

const SLOTS: usize = 48;

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum GuestCall {
    Execute,
    Signal,
    Wait,
    Present,
    EventPoll,
    EventWait,
}

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum FrameEvent {
    Draw,
    Execute,
}

pub struct GuestCallTimer(Option<Timed>);

static CARD_TIMES: Switch = Switch::new("KELVAROQ_CARD_TIMES", |value| {
    value.to_str().is_some_and(|text| !text.is_empty() && text != "0")
});

static CLOCK: FrameClock = FrameClock::new();

static DRAW_SLOTS: Counters<SLOTS> = Counters::new();
static EXECUTE_SLOTS: Counters<SLOTS> = Counters::new();
static CALL_TIMES: [Spread; 6] = [const { Spread::new() }; 6];
static WAITS_SLEPT: Counters<2> = Counters::new();

struct ThreadMarks {
    in_call: Cell<bool>,
    last_sleep: Cell<Option<(usize, u64)>>,
}

thread_local! {
    static MARKS: ThreadMarks = const {
        ThreadMarks { in_call: Cell::new(false), last_sleep: Cell::new(None) }
    };
}

#[inline]
pub fn card_times() -> bool {
    CARD_TIMES.is_on()
}

pub fn count_frame_event(event: FrameEvent) {
    if card_times() {
        CLOCK.count(event);
    }
}

pub fn time_guest_call(call: GuestCall) -> GuestCallTimer {
    GuestCallTimer(if card_times() { Timed::begin(call) } else { None })
}

impl Drop for GuestCallTimer {
    fn drop(&mut self) {
        let Some(Timed { call, began_ns }) = self.0 else { return };
        MARKS.with(|marks| marks.in_call.set(false));
        CALL_TIMES[call as usize].record(CLOCK.now().saturating_sub(began_ns) / 1_000);
    }
}

pub fn slept(us: u64) {
    if us > 0 && card_times() {
        WAITS_SLEPT.add(0, 1);
        WAITS_SLEPT.add(1, us);
    }
}

pub fn record_guest_signal(fence: usize, value: u64) {
    if card_times() {
        fences::note_signal(fence, value, CLOCK.now());
    }
}

pub fn retire_fence_signals(fence: usize, value: u64) {
    if card_times() {
        fences::note_value(fence, value, CLOCK.now());
    }
}

pub fn time_guest_sleep(place: usize, asked_ms: u32, guest_sleep: impl FnOnce()) {
    if card_times() {
        places::time_sleep(place, asked_ms, guest_sleep);
    } else {
        guest_sleep();
    }
}

pub fn log_frame_waits(frames: f64) {
    if card_times() {
        report::log(frames);
    }
}

impl GuestCall {
    fn mark_frame(self) {
        match self {
            GuestCall::Present => CLOCK.presented(),
            GuestCall::Execute => CLOCK.count(FrameEvent::Execute),
            GuestCall::Signal | GuestCall::Wait | GuestCall::EventPoll | GuestCall::EventWait => {}
        }
    }
}

#[derive(Clone, Copy)]
struct Timed {
    call: GuestCall,
    began_ns: u64,
}

impl Timed {
    fn begin(call: GuestCall) -> Option<Timed> {
        if MARKS.with(|marks| marks.in_call.replace(true)) {
            return None;
        }
        call.mark_frame();
        Some(Timed { call, began_ns: CLOCK.now() })
    }
}

struct FrameClock {
    origin: OnceLock<Instant>,
    last_present_ns: AtomicU64,
}

impl FrameClock {
    const fn new() -> FrameClock {
        FrameClock { origin: OnceLock::new(), last_present_ns: AtomicU64::new(0) }
    }

    fn now(&self) -> u64 {
        let origin = *self.origin.get_or_init(Instant::now);
        Instant::now().saturating_duration_since(origin).as_nanos() as u64
    }

    fn presented(&self) {
        self.last_present_ns.store(self.now(), Relaxed);
    }

    fn count(&self, event: FrameEvent) {
        let since_ms = self.now().saturating_sub(self.last_present_ns.load(Relaxed)) / 1_000_000;
        let slot = since_ms.min(SLOTS as u64 - 1) as usize;
        slots_of(event).add(slot, 1);
    }
}

fn slots_of(event: FrameEvent) -> &'static Counters<SLOTS> {
    match event {
        FrameEvent::Draw => &DRAW_SLOTS,
        FrameEvent::Execute => &EXECUTE_SLOTS,
    }
}
