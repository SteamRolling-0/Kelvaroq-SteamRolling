// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use super::{KINDS, Kind, MOST, pools};

#[derive(Default)]
pub(super) struct Activity {
    pub(super) misses: AtomicU64,
    pub(super) calls: AtomicU64,
    active: AtomicU64,
    pub(super) simultaneous: AtomicU64,
    pub(super) collisions: AtomicU64,
    pub(super) new_heap_fits: AtomicU64,
    pub(super) hits: AtomicU64,
    pub(super) waits: AtomicU64,
    pub(super) expired: AtomicU64,
    over_budget: AtomicU64,
    pub(super) wait_ns: AtomicU64,
    pub(super) reentrant: AtomicU64,
    pub(super) immediate: AtomicU64,
    heaps: Bytes,
}

#[derive(Default)]
struct Bytes {
    live: AtomicU64,
    peak: AtomicU64,
}

impl Bytes {
    fn add(&self, bytes: u64) {
        let live = self.live.fetch_add(bytes, Relaxed) + bytes;
        self.peak.fetch_max(live, Relaxed);
    }

    fn remove(&self, bytes: u64) {
        self.live.fetch_sub(bytes, Relaxed);
    }
}

static CLASSES: LazyLock<[Activity; KINDS]> =
    LazyLock::new(|| std::array::from_fn(|_| Activity::default()));
static DEDICATED: LazyLock<Bytes> = LazyLock::new(Bytes::default);
static TOTAL: LazyLock<Bytes> = LazyLock::new(Bytes::default);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
static FALLBACK_BYTES: AtomicU64 = AtomicU64::new(0);
static DEDICATED_COUNT: AtomicU64 = AtomicU64::new(0);
static DEDICATED_BYTES: AtomicU64 = AtomicU64::new(0);

pub(crate) fn tracking() -> bool {
    super::join_uploads() || crate::memory::census::on()
}

pub(super) fn of(kind: Kind) -> &'static Activity {
    &CLASSES[kind as usize]
}

pub(super) fn creation<T>(activity: Option<&Activity>, make: impl FnOnce() -> T) -> T {
    match activity {
        Some(a) => a.create(make),
        None => make(),
    }
}

struct Call<'a>(&'a Activity);

impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Relaxed);
    }
}

impl Activity {
    pub(super) fn create<T>(&self, make: impl FnOnce() -> T) -> T {
        self.calls.fetch_add(1, Relaxed);
        let active = self.active.fetch_add(1, Relaxed) + 1;
        let _call = Call(self);
        self.simultaneous.fetch_max(active, Relaxed);
        if active > 1 {
            self.collisions.fetch_add(1, Relaxed);
        }
        make()
    }

    pub(super) fn retry_hit(&self) {
        self.hits.fetch_add(1, Relaxed);
    }

    pub(super) fn bypass<T>(&self, reentry: bool) -> Option<T> {
        let count = if reentry {
            &self.reentrant
        } else {
            &self.immediate
        };
        count.fetch_add(1, Relaxed);
        None
    }

    pub(super) fn waited(&self, duration: Duration, expired: bool) {
        let ns = duration.as_nanos() as u64;
        self.waits.fetch_add(1, Relaxed);
        self.wait_ns.fetch_add(ns, Relaxed);
        self.expired.fetch_add(u64::from(expired), Relaxed);
        self.over_budget
            .fetch_add(u64::from(duration > super::growth::BUDGET), Relaxed);
        if crate::memory::census::on() {
            tracing::info!(ns, expired, "upload heap wait");
        }
    }
}

pub(super) fn made(kind: Kind, bytes: u64) {
    of(kind).heaps.add(bytes);
    if kind == Kind::Upload {
        TOTAL.add(bytes);
    }
}

pub(super) fn released(kind: usize, bytes: u64) {
    if !tracking() {
        return;
    }
    CLASSES[kind].heaps.remove(bytes);
    if kind == Kind::Upload as usize {
        TOTAL.remove(bytes);
    }
}

pub(crate) fn dedicated(bytes: u64) {
    DEDICATED_COUNT.fetch_add(1, Relaxed);
    DEDICATED_BYTES.fetch_add(bytes, Relaxed);
    if bytes <= MOST {
        FALLBACKS.fetch_add(1, Relaxed);
        FALLBACK_BYTES.fetch_add(bytes, Relaxed);
    }
    DEDICATED.add(bytes);
    TOTAL.add(bytes);
}

pub(crate) fn dedicated_back(bytes: u64) {
    DEDICATED.remove(bytes);
    TOTAL.remove(bytes);
}

#[cfg(test)]
pub(super) fn account() -> [u64; 6] {
    [
        FALLBACKS.load(Relaxed),
        FALLBACK_BYTES.load(Relaxed),
        DEDICATED.live.load(Relaxed),
        DEDICATED.peak.load(Relaxed),
        TOTAL.live.load(Relaxed),
        TOTAL.peak.load(Relaxed),
    ]
}

pub(super) fn sample() {
    if !crate::memory::census::on() {
        return;
    }
    let empty = {
        let pools = pools();
        pools
            .each_ref()
            .map(|p| p.heaps.iter().flatten().filter(|h| h.empty()).count())
    };
    let classes = CLASSES.each_ref().map(|a| {
        [
            a.misses.load(Relaxed),
            a.calls.load(Relaxed),
            a.simultaneous.load(Relaxed),
            a.collisions.load(Relaxed),
            a.new_heap_fits.load(Relaxed),
            a.heaps.live.load(Relaxed),
            a.heaps.peak.load(Relaxed),
        ]
    });
    let a = of(Kind::Upload);
    tracing::info!(
        ?classes,
        ?empty,
        retry_hits = a.hits.load(Relaxed),
        waits = a.waits.load(Relaxed),
        wait_ns = a.wait_ns.load(Relaxed),
        expired = a.expired.load(Relaxed),
        over_budget = a.over_budget.load(Relaxed),
        reentrant = a.reentrant.load(Relaxed),
        immediate = a.immediate.load(Relaxed),
        fallbacks = FALLBACKS.load(Relaxed),
        fallback_bytes = FALLBACK_BYTES.load(Relaxed),
        dedicated_count = DEDICATED_COUNT.load(Relaxed),
        dedicated_bytes = DEDICATED_BYTES.load(Relaxed),
        dedicated_live = DEDICATED.live.load(Relaxed),
        dedicated_peak = DEDICATED.peak.load(Relaxed),
        upload_live = TOTAL.live.load(Relaxed),
        upload_peak = TOTAL.peak.load(Relaxed),
        "heap growth by kind [miss, create, max concurrent, overlap, fit in concurrent heap, live, peak]"
    );
}
