// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::admission;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    Budget,
    MapUndone,
    Room,
}

const EVERY: Duration = Duration::from_secs(30);

static SINCE_START: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

static SAID: Mutex<Option<(Instant, [u64; 3])>> = Mutex::new(None);

#[derive(Clone, Copy, Debug)]
pub(super) struct Pool {
    pub used: u64,
    pub peak: u64,
    pub budget: u64,
}

pub(super) fn add(cause: Cause, n: u64) {
    SINCE_START[cause as usize].fetch_add(n, Relaxed);
}

pub(super) fn totals() -> [u64; 3] {
    SINCE_START.each_ref().map(|c| c.load(Relaxed))
}

pub(super) fn line(pool: Pool) {
    let now = Instant::now();
    let totals = totals();
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let Some((at, before)) = *said else {
        *said = Some((now, [0; 3]));
        return;
    };
    let elapsed = now.duration_since(at);
    if elapsed < EVERY {
        return;
    }
    *said = Some((now, totals));
    drop(said);
    let window = std::array::from_fn(|i| totals[i].saturating_sub(before[i]));
    static BY_SIZE: admission::Since = admission::Since::new();
    let by_size = BY_SIZE.take();
    let said = text(
        elapsed.as_secs(),
        window,
        totals.iter().sum(),
        pool,
        &by_size,
    );
    tracing::info!("{said}{}", super::backoff::said());
}

fn text(
    seconds: u64,
    [budget, undone, room]: [u64; 3],
    since_start: u64,
    pool: Pool,
    by_size: &admission::Counts,
) -> String {
    let mb = |b: u64| b >> 20;
    let share = (pool.peak * 100).checked_div(pool.budget).unwrap_or(0);
    format!(
        "stream pool over the last {seconds} s: hand-outs refused {budget} for the budget, {undone} maps undone, \
         {room} for room in the arena ({since_start} since the start); in use {} MB of a {} MB budget, peak {} MB \
         ({share}% of the budget); requests {}",
        mb(pool.used),
        mb(pool.budget),
        mb(pool.peak),
        by_size.said(),
    )
}
