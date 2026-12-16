// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, Instant};

use crate::diag::lock_waits::{self, Lock};

pub const STRIPES: usize = 64;

pub const NESTED_WAIT: Duration = Duration::from_millis(20);

pub fn per_block() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_GLOBAL_TABLE_LOCKS").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "global tables: a frame's first binds of two blocks run side by side, one lock per block \
             (KELVAROQ_GLOBAL_TABLE_LOCKS=0: one lock for every block)"
        );
        on
    })
}

pub struct Gate {
    blocks: [Mutex<()>; STRIPES],
    one: Mutex<()>,
    counts: [AtomicU64; 4],
    nested_wait: Duration,
}

const FIRST: usize = 0;
const NESTED: usize = 1;
const NESTED_WAITED: usize = 2;
const NESTED_WENT_ON: usize = 3;

impl Gate {
    pub const fn new() -> Gate {
        Gate::waiting_nested(NESTED_WAIT)
    }

    pub const fn waiting_nested(nested_wait: Duration) -> Gate {
        Gate {
            blocks: [const { Mutex::new(()) }; STRIPES],
            one: Mutex::new(()),
            counts: [const { AtomicU64::new(0) }; 4],
            nested_wait,
        }
    }

    pub fn bind<R>(&'static self, block: usize, per_block: bool, bind: impl FnOnce() -> R) -> R {
        if per_block {
            self.bind_per_block(block, bind)
        } else {
            self.bind_one(bind)
        }
    }

    fn bind_per_block<R>(&'static self, block: usize, bind: impl FnOnce() -> R) -> R {
        let stripe = block % STRIPES;
        let bit = 1u64 << stripe;
        let held = HELD.get();
        let me = self as *const Gate as usize;
        let mine = if held.gate == me { held.stripes } else { 0 };
        if mine & bit != 0 {
            return bind();
        }
        let nested = mine != 0;
        let lock = &self.blocks[stripe];
        let guard = match lock.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) if nested => {
                let since = Instant::now();
                self.counts[NESTED_WAITED].fetch_add(1, Ordering::Relaxed);
                let Some(guard) = wait_for(lock, since + self.nested_wait) else {
                    lock_waits::waited(Lock::GlobalTables, since);
                    self.counts[NESTED_WENT_ON].fetch_add(1, Ordering::Relaxed);
                    return bind();
                };
                lock_waits::waited(Lock::GlobalTables, since);
                guard
            }
            Err(TryLockError::WouldBlock) => {
                let since = Instant::now();
                let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                lock_waits::waited(Lock::GlobalTables, since);
                guard
            }
        };
        self.counts[if nested { NESTED } else { FIRST }].fetch_add(1, Ordering::Relaxed);
        let holding = Holding::set(
            Held {
                gate: me,
                stripes: mine | bit,
            },
            held,
        );
        let result = bind();
        drop(holding);
        drop(guard);
        result
    }

    fn bind_one<R>(&'static self, bind: impl FnOnce() -> R) -> R {
        let held = HELD.get();
        if held.gate == self as *const Gate as usize && held.stripes != 0 {
            return bind();
        }
        let guard = lock_waits::lock(Lock::GlobalTables, &self.one);
        self.counts[FIRST].fetch_add(1, Ordering::Relaxed);
        let holding = Holding::set(
            Held {
                gate: self as *const Gate as usize,
                stripes: u64::MAX,
            },
            held,
        );
        let result = bind();
        drop(holding);
        drop(guard);
        result
    }

    pub fn counts(&self) -> [u64; 4] {
        self.counts.each_ref().map(|c| c.load(Ordering::Relaxed))
    }
}

fn wait_for(lock: &Mutex<()>, until: Instant) -> Option<MutexGuard<'_, ()>> {
    loop {
        match lock.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => return None,
            Err(TryLockError::WouldBlock) => std::thread::yield_now(),
        }
    }
}

impl Default for Gate {
    fn default() -> Gate {
        Gate::new()
    }
}

#[derive(Clone, Copy)]
struct Held {
    gate: usize,
    stripes: u64,
}

thread_local! {
    static HELD: Cell<Held> = const { Cell::new(Held { gate: 0, stripes: 0 }) };
}

struct Holding(Held);

impl Holding {
    fn set(now: Held, before: Held) -> Holding {
        HELD.set(now);
        Holding(before)
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        HELD.set(self.0);
    }
}

pub static GATE: Gate = Gate::new();

pub fn first_bind<R>(block: usize, bind: impl FnOnce() -> R) -> R {
    GATE.bind(block, per_block(), bind)
}

pub const RINGS_WAIT_LIMIT: Duration = Duration::from_secs(20);

pub fn rings_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_GLOBAL_TABLE_RINGS_WAIT").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "global tables: a frame's first bind waits for the descriptor rings the title's renderer start-up \
             makes, as the console's order has it (KELVAROQ_GLOBAL_TABLE_RINGS_WAIT=0: no wait)"
        );
        on
    })
}

pub struct Rings {
    hooked: AtomicBool,
    made: AtomicBool,
    gave_up: AtomicBool,
    counts: [AtomicU64; 3],
}

const WAITED: usize = 0;
const WAITED_OUT: usize = 1;
const LONGEST_US: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingsWait {
    None,
    Waited(Duration),
    WentOn(Duration),
}

impl Rings {
    pub const fn new() -> Rings {
        Rings {
            hooked: AtomicBool::new(false),
            made: AtomicBool::new(false),
            gave_up: AtomicBool::new(false),
            counts: [const { AtomicU64::new(0) }; 3],
        }
    }

    pub fn hooked(&self) {
        self.hooked.store(true, Ordering::Release);
    }

    pub fn made(&self) {
        self.made.store(true, Ordering::Release);
    }

    pub fn are_made(&self) -> bool {
        self.made.load(Ordering::Acquire)
    }

    pub fn wait(&self, on: bool, limit: Duration) -> RingsWait {
        if self.made.load(Ordering::Acquire)
            || !on
            || !self.hooked.load(Ordering::Acquire)
            || self.gave_up.load(Ordering::Relaxed)
        {
            return RingsWait::None;
        }
        let since = Instant::now();
        let mut pause = Duration::from_micros(50);
        let (waited, made) = loop {
            if self.made.load(Ordering::Acquire) {
                break (since.elapsed(), true);
            }
            let waited = since.elapsed();
            if waited >= limit {
                break (waited, false);
            }
            std::thread::sleep(pause.min(limit - waited));
            pause = (pause * 2).min(Duration::from_millis(2));
        };
        self.counts[WAITED].fetch_add(1, Ordering::Relaxed);
        if !made {
            self.gave_up.store(true, Ordering::Relaxed);
            self.counts[WAITED_OUT].fetch_add(1, Ordering::Relaxed);
        }
        let micros = u64::try_from(waited.as_micros()).unwrap_or(u64::MAX);
        self.counts[LONGEST_US].fetch_max(micros, Ordering::Relaxed);
        if made {
            RingsWait::Waited(waited)
        } else {
            RingsWait::WentOn(waited)
        }
    }

    pub fn counts(&self) -> (u64, u64, Duration) {
        (
            self.counts[WAITED].load(Ordering::Relaxed),
            self.counts[WAITED_OUT].load(Ordering::Relaxed),
            Duration::from_micros(self.counts[LONGEST_US].load(Ordering::Relaxed)),
        )
    }
}

impl Default for Rings {
    fn default() -> Rings {
        Rings::new()
    }
}

pub static RINGS: Rings = Rings::new();

pub fn rings_hooked() {
    RINGS.hooked();
}

pub fn rings_made() {
    RINGS.made();
}

pub fn wait_for_rings() {
    if RINGS.are_made() {
        return;
    }
    match RINGS.wait(rings_wait(), RINGS_WAIT_LIMIT) {
        RingsWait::None => {}
        RingsWait::Waited(waited) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::info!(
                    waited_ms = waited.as_millis() as u64,
                    "global tables: a frame's first bind waited for the descriptor rings, which the title's \
                     renderer start-up had not made yet"
                );
            }
        }
        RingsWait::WentOn(waited) => tracing::warn!(
            waited_ms = waited.as_millis() as u64,
            "global tables: a frame's first bind went on without the descriptor rings after the limit: they \
             may still be empty"
        ),
    }
}

pub fn said() -> String {
    let [first, nested, waited, went_on] = GATE.counts();
    let (ring_waits, ring_went_on, ring_longest) = RINGS.counts();
    format!(
        "global table binds: {} lock, {first} first binds, {nested} nested binds of another block ({waited} found \
         it held, {went_on} went on without it); {ring_waits} first binds waited for the descriptor rings \
         (longest {} ms, {ring_went_on} went on without them)",
        if per_block() { "a block's" } else { "one" },
        ring_longest.as_millis()
    )
}
