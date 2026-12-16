// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
    Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
    TryLockResult,
};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    GlobalTables,
    FeedAnnounce,
    FeedSend,
    ViewHeap,
    OwnedUploads,
    Mips,
}

const LOCKS: usize = 6;

const NAMES: [&str; LOCKS] = [
    "global tables",
    "fed heap announcements",
    "fed heap sends",
    "view heap",
    "object uploads",
    "mips",
];

static TOTALS: [[AtomicU64; 3]; LOCKS] = [const { [const { AtomicU64::new(0) }; 3] }; LOCKS];

#[inline]
pub fn waited(lock: Lock, since: Instant) {
    add(&TOTALS[lock as usize], since);
}

fn add([waits, total, longest]: &[AtomicU64; 3], since: Instant) {
    let ns = since.elapsed().as_nanos() as u64;
    waits.fetch_add(1, Ordering::Relaxed);
    total.fetch_add(ns, Ordering::Relaxed);
    longest.fetch_max(ns, Ordering::Relaxed);
}

#[inline]
pub fn lock<T>(lock: Lock, mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    take(&TOTALS[lock as usize], mutex)
}

#[inline]
fn take<'a, T>(totals: &[AtomicU64; 3], mutex: &'a Mutex<T>) -> MutexGuard<'a, T> {
    match mutex.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => {
            let since = Instant::now();
            let guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
            add(totals, since);
            guard
        }
    }
}

#[inline]
pub fn read<T>(lock: Lock, rwlock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    taken(&TOTALS[lock as usize], rwlock.try_read(), || {
        rwlock.read().unwrap_or_else(PoisonError::into_inner)
    })
}

#[inline]
pub fn write<T>(lock: Lock, rwlock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    taken(&TOTALS[lock as usize], rwlock.try_write(), || {
        rwlock.write().unwrap_or_else(PoisonError::into_inner)
    })
}

#[inline]
fn taken<G>(totals: &[AtomicU64; 3], tried: TryLockResult<G>, wait: impl FnOnce() -> G) -> G {
    match tried {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => {
            let since = Instant::now();
            let guard = wait();
            add(totals, since);
            guard
        }
    }
}

pub fn said() -> String {
    let mut text =
        String::from("lock waits since the start (takes that waited, ms waited, the longest ms):");
    for (i, name) in NAMES.iter().enumerate() {
        let [waits, ns, longest] = TOTALS[i].each_ref().map(|c| c.load(Ordering::Relaxed));
        text.push_str(&format!(
            "{} {name} {waits} ({:.1}, {:.2})",
            if i == 0 { "" } else { ";" },
            ns as f64 / 1e6,
            longest as f64 / 1e6
        ));
    }
    text.push_str(&format!("; {}", crate::submission::table_binds::said()));
    text
}

fn line_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_LOCK_WAITS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("lock waits: written every 5 s (KELVAROQ_LOCK_WAITS=1)");
        }
        on
    })
}

struct Summed {
    since: Option<Instant>,
    frames: f64,
    at_start: [[u64; 3]; LOCKS],
}

static SUMMED: Mutex<Summed> = Mutex::new(Summed {
    since: None,
    frames: 0.0,
    at_start: [[0; 3]; LOCKS],
});

pub(crate) fn line(frames: f64) {
    if !line_on() {
        return;
    }
    let mut s = SUMMED.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let now_totals: [[u64; 3]; LOCKS] = std::array::from_fn(totals_at);
    let since = match s.since {
        Some(since) => since,
        None => {
            s.since = Some(now);
            s.at_start = now_totals;
            return;
        }
    };
    s.frames += frames;
    if now - since < Duration::from_secs(5) || s.frames < 1.0 {
        return;
    }
    let f = s.frames;
    let mut text = String::new();
    for (i, name) in NAMES.iter().enumerate() {
        let waits = now_totals[i][0].saturating_sub(s.at_start[i][0]) as f64 / f;
        let ms = now_totals[i][1].saturating_sub(s.at_start[i][1]) as f64 / 1e6 / f;
        text.push_str(&format!(
            "{}{name} {waits:.1} ({ms:.3} ms, the longest {:.2} ms)",
            if i == 0 { "" } else { "; " },
            now_totals[i][2] as f64 / 1e6
        ));
    }
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "lock waits per frame over {f:.0} frames, takes that waited (milliseconds waited): {text}; {}",
        crate::submission::table_binds::said()
    );
    *s = Summed {
        since: Some(now),
        frames: 0.0,
        at_start: now_totals,
    };
}

fn totals_at(i: usize) -> [u64; 3] {
    TOTALS[i].each_ref().map(|c| c.load(Ordering::Relaxed))
}
