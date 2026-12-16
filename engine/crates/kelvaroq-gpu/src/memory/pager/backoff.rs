// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var("KELVAROQ_PAGER_REFUSAL_BACKOFF").ok().as_deref());
        if on {
            tracing::info!(
                "streamed memory: a thread refused again with nothing given back waits before it asks again, past \
                 {FREE_ROUNDS} rounds at once: 1 ms, doubled each round up to 8 ms, ended at once by a release or a \
                 budget change (KELVAROQ_PAGER_REFUSAL_BACKOFF on: unset or =1; =0 asks again at once)"
            );
        } else {
            tracing::info!(
                "streamed memory: a refused thread asks again at once (KELVAROQ_PAGER_REFUSAL_BACKOFF=0; unset or =1 \
                 waits)"
            );
        }
        on
    })
}

fn on_unless_zero(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) const FREE_ROUNDS: u32 = 16;
pub(super) const FIRST: Duration = Duration::from_millis(1);
pub(super) const LONGEST: Duration = Duration::from_millis(8);
pub(super) const CLOSE: Duration = Duration::from_millis(2);
pub(super) const ROUND: usize = 32;
const QUICKEST: Duration = Duration::from_micros(1);

pub(super) type Request = (usize, u64);

static EPOCH: AtomicU64 = AtomicU64::new(0);
static WAITERS: AtomicUsize = AtomicUsize::new(0);
static ROOM: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
static WAITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

thread_local! {
    static STREAK: RefCell<Streak> = const { RefCell::new(Streak::NEW) };
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Streak {
    epoch: u64,
    round: [Request; ROUND],
    len: usize,
    rounds: u32,
    last: Option<Instant>,
    pace: Duration,
    budget: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub(super) wait: Duration,
    pub(super) pace: Duration,
    pub(super) budget: bool,
}

impl Streak {
    pub(super) const NEW: Streak = Streak {
        epoch: 0,
        round: [(0, 0); ROUND],
        len: 0,
        rounds: 0,
        last: None,
        pace: Duration::ZERO,
        budget: false,
    };

    pub(super) fn running(&self) -> bool {
        self.last.is_some()
    }

    pub(super) fn before(&mut self, request: Request, epoch: u64, now: Instant) -> Option<Plan> {
        let last = self.last?;
        if epoch != self.epoch || now.saturating_duration_since(last) >= CLOSE {
            *self = Streak::NEW;
            return None;
        }
        if self.len < ROUND && !self.round[..self.len].contains(&request) {
            return None;
        }
        self.rounds = self.rounds.saturating_add(1);
        self.len = 0;
        let past = self.rounds.saturating_sub(FREE_ROUNDS);
        (past > 0).then(|| Plan {
            wait: wait_of_round(past),
            pace: self.pace,
            budget: self.budget,
        })
    }

    pub(super) fn handed_out(&mut self) {
        if self.running() {
            *self = Streak::NEW;
        }
    }

    pub(super) fn refused(&mut self, request: Request, epoch: u64, now: Instant, waited: Duration, budget: bool) {
        match self.last {
            Some(last) => self.pace = now.saturating_duration_since(last).saturating_sub(waited),
            None => self.epoch = epoch,
        }
        if self.len == ROUND {
            self.len = 0;
        }
        self.round[self.len] = request;
        self.len += 1;
        self.last = Some(now);
        self.budget = budget;
    }
}

pub(super) fn wait_of_round(past: u32) -> Duration {
    let doubled = FIRST.saturating_mul(1u32 << past.saturating_sub(1).min(16));
    doubled.min(LONGEST)
}

pub(super) fn stood_for(waited: Duration, pace: Duration) -> u64 {
    let pace = pace.max(QUICKEST).as_nanos();
    u64::try_from((waited.as_nanos() + pace / 2) / pace).unwrap_or(u64::MAX)
}

pub(super) fn room_changed() {
    if !on() {
        return;
    }
    EPOCH.fetch_add(1, Ordering::SeqCst);
    if WAITERS.load(Ordering::SeqCst) != 0 {
        let _room = ROOM.0.lock().unwrap_or_else(PoisonError::into_inner);
        ROOM.1.notify_all();
    }
}

pub(super) fn wait_for(epoch: u64, most: Duration) -> Duration {
    let began = Instant::now();
    WAITERS.fetch_add(1, Ordering::SeqCst);
    let mut room = ROOM.0.lock().unwrap_or_else(PoisonError::into_inner);
    while EPOCH.load(Ordering::SeqCst) == epoch {
        let left = most.saturating_sub(began.elapsed());
        if left.is_zero() {
            break;
        }
        room = ROOM.1.wait_timeout(room, left).unwrap_or_else(PoisonError::into_inner).0;
    }
    drop(room);
    WAITERS.fetch_sub(1, Ordering::SeqCst);
    began.elapsed()
}

pub(super) struct Ask {
    request: Request,
    epoch: u64,
    waited: Duration,
}

pub(super) fn ask(map: usize, total: u64) -> Ask {
    let epoch = EPOCH.load(Ordering::SeqCst);
    let request = (map, total);
    let plan = STREAK.with_borrow_mut(|s| {
        if !s.running() {
            return None;
        }
        s.before(request, epoch, Instant::now())
    });
    let waited = plan.map_or(Duration::ZERO, |plan| {
        let waited = wait_for(epoch, plan.wait);
        WAITS[0].fetch_add(1, Ordering::Relaxed);
        WAITS[1].fetch_add(u64::try_from(waited.as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
        if plan.budget {
            WAITS[2].fetch_add(stood_for(waited, plan.pace), Ordering::Relaxed);
        }
        waited
    });
    super::admission::forget_last();
    Ask { request, epoch, waited }
}

impl Ask {
    pub(super) fn answered(self, done: bool) {
        STREAK.with_borrow_mut(|s| {
            if done {
                s.handed_out();
            } else {
                let budget = super::admission::last_was_budget();
                s.refused(self.request, self.epoch, Instant::now(), self.waited, budget);
            }
        });
    }
}

pub(super) fn stood_for_since_start() -> u64 {
    WAITS[2].load(Ordering::Relaxed)
}

pub(super) fn said() -> String {
    if !on() {
        return String::new();
    }
    let [waits, ns, stood] = WAITS.each_ref().map(|c| c.load(Ordering::Relaxed));
    format!(
        "; refused threads waited {waits} times since the start, {} ms in all, standing for {stood} refusals for the \
         budget (KELVAROQ_PAGER_REFUSAL_BACKOFF)",
        ns / 1_000_000
    )
}
