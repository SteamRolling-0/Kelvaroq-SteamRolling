// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Record,
    Submit,
}

fn mode_of(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("0") => Mode::Off,
        Some("record") => Mode::Record,
        _ => Mode::Submit,
    }
}

fn mode() -> Mode {
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = mode_of(std::env::var("KELVAROQ_HEAP_PASS_GATE").ok().as_deref());
        let said = match mode {
            Mode::Off => "off, a frame counts as passed when its pass starts",
            Mode::Record => "a list that comes while the frame's pass runs waits for it while recording",
            Mode::Submit => "a list that comes while the frame's pass runs is recorded at once and submitted after the pass",
        };
        tracing::info!("heap pass gate (KELVAROQ_HEAP_PASS_GATE): {said}");
        mode
    })
}

pub(crate) const WAIT_LIMIT: Duration = Duration::from_secs(2);

pub(super) fn stamp_of(frame: u64) -> u64 {
    frame.saturating_add(1)
}

#[derive(Clone, Copy, Debug, Default)]
struct Stamps {
    passed: u64,
    claimed: u64,
}

pub(crate) struct FrameGate {
    stamps: Mutex<Stamps>,
    moved: Condvar,
}

pub(super) enum Entry<'a> {
    Run(Turn<'a>),
    Passed,
    Due(u64),
}

pub(super) struct Turn<'a> {
    gate: &'a FrameGate,
    stamp: u64,
    published: bool,
    done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Waited {
    Ready,
    Ended,
    GivenUp,
    TimedOut,
}

impl FrameGate {
    pub(crate) const fn new() -> Self {
        Self { stamps: Mutex::new(Stamps { passed: 0, claimed: 0 }), moved: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, Stamps> {
        self.stamps.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn enter(&self, frame: u64) -> Entry<'_> {
        self.enter_as(frame, mode())
    }

    pub(super) fn enter_as(&self, frame: u64, mode: Mode) -> Entry<'_> {
        let stamp = stamp_of(frame);
        let mut s = self.lock();
        if s.passed >= stamp {
            return Entry::Passed;
        }
        match mode {
            Mode::Off => {
                s.passed = stamp;
                s.claimed = s.claimed.max(stamp);
                return Entry::Run(Turn { gate: self, stamp, published: true, done: false });
            }
            Mode::Record => {
                while s.claimed >= stamp && s.passed < stamp {
                    s = self.moved.wait(s).unwrap_or_else(|e| e.into_inner());
                }
                if s.passed >= stamp {
                    return Entry::Passed;
                }
            }
            Mode::Submit => {
                if s.claimed >= stamp {
                    return Entry::Due(stamp);
                }
            }
        }
        s.claimed = stamp;
        Entry::Run(Turn { gate: self, stamp, published: false, done: false })
    }

    pub(crate) fn wait_passed(&self, stamp: u64, limit: Duration) -> Waited {
        let mut s = self.lock();
        if s.passed >= stamp {
            return Waited::Ready;
        }
        let until = Instant::now() + limit;
        loop {
            if s.passed >= stamp {
                return Waited::Ended;
            }
            if s.claimed < stamp {
                return Waited::GivenUp;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Waited::TimedOut;
            }
            s = self.moved.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    #[cfg(test)]
    fn passed(&self, frame: u64) -> bool {
        self.lock().passed >= frame.saturating_add(1)
    }
}

impl Turn<'_> {
    pub(super) fn stamp(&self) -> u64 {
        self.stamp
    }

    pub(super) fn done(mut self) {
        self.done = true;
        if self.published {
            return;
        }
        let mut s = self.gate.lock();
        s.passed = s.passed.max(self.stamp);
        drop(s);
        self.gate.moved.notify_all();
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if self.done || self.published {
            return;
        }
        let mut s = self.gate.lock();
        if s.claimed == self.stamp {
            s.claimed = s.passed;
        }
        drop(s);
        self.gate.moved.notify_all();
    }
}

pub(crate) static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
pub(crate) const DUE: usize = 0;
const WAITS: usize = 1;
const WAIT_MICROS: usize = 2;
const GIVEN_UP: usize = 3;
const TIMED_OUT: usize = 4;

pub(crate) fn wait_counted(gate: &FrameGate, stamp: u64) -> Waited {
    let started = Instant::now();
    let waited = gate.wait_passed(stamp, WAIT_LIMIT);
    match waited {
        Waited::Ready => {}
        Waited::Ended => {
            let elapsed = started.elapsed();
            COUNTS[WAITS].fetch_add(1, Ordering::Relaxed);
            COUNTS[WAIT_MICROS].fetch_add(elapsed.as_micros() as u64, Ordering::Relaxed);
            super::watch_stats::waited(elapsed);
        }
        Waited::GivenUp => {
            COUNTS[GIVEN_UP].fetch_add(1, Ordering::Relaxed);
        }
        Waited::TimedOut => {
            COUNTS[TIMED_OUT].fetch_add(1, Ordering::Relaxed);
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    stamp,
                    "heap pass gate: a submission waited {} ms for the heap pass its lists skipped, and goes without it \
                     (said once; counted)",
                    WAIT_LIMIT.as_millis()
                );
            });
        }
    }
    waited
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GateAt {
    Start,
    Uploads,
}

pub(crate) fn waits_at(at: GateAt, late: bool) -> bool {
    match at {
        GateAt::Start => !late,
        GateAt::Uploads => late,
    }
}

fn late_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn late_with(asked: bool, carried_ahead: bool) -> bool {
    asked && !carried_ahead
}

pub(crate) fn gate_late() -> bool {
    static LATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LATE.get_or_init(|| {
        let asked = late_of(std::env::var("KELVAROQ_HEAP_GATE_LATE").ok().as_deref());
        let late = late_with(asked, super::order::on());
        tracing::info!(
            asked,
            late,
            "heap pass gate: a submission whose lists skipped a pass still running prepares beside it and waits for \
             its end before its uploads and sends (KELVAROQ_HEAP_GATE_LATE=0, or the pass's refreshes carried ahead \
             of its lists: before its lock)"
        );
        late
    })
}

pub(crate) struct PassWait {
    due: u64,
    late: bool,
}

impl PassWait {
    pub(crate) fn new(due: u64, late: bool) -> PassWait {
        PassWait { due, late }
    }

    pub(crate) fn at(&mut self, gate: &FrameGate, at: GateAt) -> bool {
        if self.due == 0 || !waits_at(at, self.late) {
            return false;
        }
        let stamp = std::mem::take(&mut self.due);
        wait_counted(gate, stamp) == Waited::Ended
    }
}

pub(crate) fn line(frames: f64) {
    static WINDOW: Mutex<Option<(Instant, f64)>> = Mutex::new(None);
    let frames = {
        let mut window = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let (since, counted) = window.get_or_insert((Instant::now(), 0.0));
        *counted += frames;
        if since.elapsed() < Duration::from_secs(5) {
            return;
        }
        let counted = *counted;
        *window = Some((Instant::now(), 0.0));
        counted
    };
    let c = COUNTS.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    if c.iter().all(|&n| n == 0) {
        return;
    }
    tracing::info!(
        "heap pass gate: lists recorded while their frame's pass ran {} ({:.2} a frame); their submissions that \
         waited for it {} ({:.2} ms in all); passes given up {}, waits past {} ms {}",
        c[DUE],
        c[DUE] as f64 / frames.max(1.0),
        c[WAITS],
        c[WAIT_MICROS] as f64 / 1e3,
        c[GIVEN_UP],
        WAIT_LIMIT.as_millis(),
        c[TIMED_OUT],
    );
}
