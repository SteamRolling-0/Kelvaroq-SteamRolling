// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

pub const MOST_WAIT: Duration = Duration::from_millis(2);

#[derive(Default)]
struct Turns {
    asked: u64,
    served: u64,
}

pub struct Fresh {
    turns: Mutex<Turns>,
    wake: Condvar,
    done: Condvar,
}

impl Fresh {
    pub const fn new() -> Fresh {
        Fresh { turns: Mutex::new(Turns { asked: 0, served: 0 }), wake: Condvar::new(), done: Condvar::new() }
    }

    fn turns(&self) -> MutexGuard<'_, Turns> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn next_turn(&self, period: Duration) -> u64 {
        let turns = self.turns();
        let turns = if turns.asked == turns.served {
            self.wake.wait_timeout_while(turns, period, |t| t.asked == t.served).unwrap_or_else(PoisonError::into_inner).0
        } else {
            turns
        };
        turns.asked
    }

    pub fn served(&self, turn: u64) {
        let mut turns = self.turns();
        turns.served = turns.served.max(turn);
        self.done.notify_all();
    }

    pub fn ask(&self, most: Duration) -> bool {
        let mut turns = self.turns();
        turns.asked += 1;
        let mine = turns.asked;
        self.wake.notify_one();
        let turns =
            self.done.wait_timeout_while(turns, most, |t| t.served < mine).unwrap_or_else(PoisonError::into_inner).0;
        turns.served >= mine
    }
}

impl Default for Fresh {
    fn default() -> Fresh {
        Fresh::new()
    }
}

pub static FRESH: Fresh = Fresh::new();

pub static POLLING: AtomicBool = AtomicBool::new(false);

static ASKED: AtomicU64 = AtomicU64::new(0);
static IN_TIME: AtomicU64 = AtomicU64::new(0);
static WAITED_US: AtomicU64 = AtomicU64::new(0);

pub fn wanted_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = wanted_by(std::env::var("KELVAROQ_INPUT_POLL_AT_TICK").ok().as_deref());
        if on {
            tracing::info!(
                "input: a reading of the pads and the keyboard is taken right before each game tick, after the \
                 latency sleep (KELVAROQ_INPUT_POLL_AT_TICK=0: the 8 ms cadence alone)"
            );
        } else {
            tracing::info!("input: readings from the 8 ms cadence alone (KELVAROQ_INPUT_POLL_AT_TICK=0)");
        }
        on
    })
}

pub fn before_tick() {
    if !POLLING.load(Relaxed) || !on() {
        return;
    }
    let _zone = kelvaroq_tracy::zone!("input: a fresh reading before the game tick");
    let began = Instant::now();
    let came = FRESH.ask(MOST_WAIT);
    ASKED.fetch_add(1, Relaxed);
    IN_TIME.fetch_add(u64::from(came), Relaxed);
    WAITED_US.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
}

pub fn line() {
    let asked = ASKED.swap(0, Relaxed);
    if asked == 0 {
        return;
    }
    tracing::debug!(
        "input: fresh readings before a game tick: {} asked, {} in time, {:.2} ms waited on average",
        asked,
        IN_TIME.swap(0, Relaxed),
        WAITED_US.swap(0, Relaxed) as f64 / 1e3 / asked as f64,
    );
}
