// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::memory::commit;

const MB: u64 = 1 << 20;
const WAIT: Duration = Duration::from_millis(250);
static PRESSURE: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("KELVAROQ_BLOB_QUEUE_PRESSURE").map_or(true, |v| v.trim() != "0")
});

thread_local! {
    static COMPILER: Cell<bool> = const { Cell::new(false) };
}

pub(in crate::pipeline) fn on_compiler_thread() {
    COMPILER.set(true);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Limit {
    Fixed(u64),
    Commit,
    Guarded(u64),
}

impl Limit {
    fn configured(value: Option<&str>, pressure: bool) -> Self {
        match value.and_then(|v| v.trim().parse::<u64>().ok()) {
            Some(0) => Self::Fixed(u64::MAX),
            Some(mb) => Self::Fixed(mb.saturating_mul(MB)),
            None if pressure => Self::Commit,
            None => Self::Fixed(64 * MB),
        }
    }

    fn guarded(self, on: bool) -> Self {
        if !on {
            return self;
        }
        match self {
            Self::Fixed(n) | Self::Guarded(n) => Self::Guarded(n),
            Self::Commit => Self::Guarded(u64::MAX),
        }
    }

    fn bytes(self, physical: bool, sample: impl FnOnce() -> commit::Room) -> u64 {
        match self {
            Self::Fixed(bytes) => bytes,
            Self::Commit => (sample().budget_mb(physical, 0).saturating_mul(MB) / 8).min(256 * MB),
            Self::Guarded(cap) => {
                let room = sample();
                if room == commit::Room::UNKNOWN {
                    return 0;
                }
                cap.min(room.budget_mb(physical, 0).min(2048) * MB / 8)
            }
        }
    }
}

pub(super) struct Credit {
    limit: Limit,
    pending: Mutex<u64>,
    returned: Condvar,
    peak: AtomicU64,
}

pub(super) struct Held {
    credit: &'static Credit,
    bytes: u64,
}

impl Credit {
    const fn new(limit: Limit) -> Self {
        Self {
            limit,
            pending: Mutex::new(0),
            returned: Condvar::new(),
            peak: AtomicU64::new(0),
        }
    }

    pub(super) fn take(&'static self, bytes: u64) -> Option<Held> {
        let may_wait = !matches!(self.limit, Limit::Guarded(_)) && *PRESSURE && COMPILER.get();
        self.reserve(bytes, may_wait, WAIT)
    }

    fn reserve(&'static self, bytes: u64, may_wait: bool, patience: Duration) -> Option<Held> {
        let start = Instant::now();
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let bound = self.bound();
            if bytes > bound {
                return None;
            }
            if *pending <= bound - bytes {
                *pending += bytes;
                self.peak.fetch_max(*pending, Relaxed);
                return Some(Held {
                    credit: self,
                    bytes,
                });
            }
            let remaining = patience.saturating_sub(start.elapsed());
            if !may_wait || remaining.is_zero() {
                return None;
            }
            (pending, _) = self
                .returned
                .wait_timeout(pending, remaining)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    pub(super) fn bound(&self) -> u64 {
        self.limit.bytes(commit::physical_budgets_on(), || {
            if matches!(self.limit, Limit::Guarded(_)) {
                commit::room_now()
            } else {
                commit::room()
            }
        })
    }

    pub(super) fn pending(&self) -> u64 {
        *self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn peak(&self) -> u64 {
        self.peak.load(Relaxed)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        *self
            .credit
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner()) -= self.bytes;
        self.credit.returned.notify_all();
    }
}

pub(super) fn credit() -> &'static Credit {
    static CREDIT: OnceLock<Credit> = OnceLock::new();
    CREDIT.get_or_init(|| {
        let limit = Limit::configured(
            std::env::var("KELVAROQ_BLOB_QUEUE_MB").ok().as_deref(),
            *PRESSURE,
        )
        .guarded(crate::pipeline::pressure::on());
        tracing::info!(
            ?limit,
            worker_wait = *PRESSURE && !matches!(limit, Limit::Guarded(_)),
            "pipeline blob writer credit"
        );
        Credit::new(limit)
    })
}

static KEPT_BACK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(super) fn kept_back(credit: &Credit, bytes: u64) {
    KEPT_BACK[1].fetch_add(bytes, Relaxed);
    KEPT_BACK[2].fetch_max(bytes, Relaxed);
    if KEPT_BACK[0].fetch_add(1, Relaxed) == 0 {
        tracing::info!(
            blob_kb = bytes >> 10,
            queue_mb = credit.pending() >> 20,
            bound_mb = credit.bound() >> 20,
            "pipeline blobs: the writer's queue is full, a blob is not queued; its pipeline is used as made and its \
             entry left to a later Preparation (the counts in the driver's compiles line)"
        );
    }
}

pub(super) fn kept_back_counts() -> (u64, u64, u64) {
    (
        KEPT_BACK[0].load(Relaxed),
        KEPT_BACK[1].load(Relaxed) >> 20,
        KEPT_BACK[2].load(Relaxed) >> 10,
    )
}
