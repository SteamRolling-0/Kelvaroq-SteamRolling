// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

pub(crate) const SHARDS: usize = 16;

pub(crate) struct Spread<const N: usize> {
    shards: [Shard<N>; SHARDS],
}

#[repr(align(128))]
struct Shard<const N: usize>([AtomicU64; N]);

impl<const N: usize> Spread<N> {
    pub(crate) const fn new() -> Self {
        Self {
            shards: [const { Shard([const { AtomicU64::new(0) }; N]) }; SHARDS],
        }
    }

    #[inline]
    pub(crate) fn add(&self, k: usize, by: u64) {
        self.shards[shard()].0[k].fetch_add(by, Relaxed);
    }

    pub(crate) fn get(&self, k: usize) -> u64 {
        self.shards.iter().map(|s| s.0[k].load(Relaxed)).sum()
    }

    #[cfg_attr(not(any(test, feature = "diagnostics")), allow(dead_code))]
    pub(crate) fn take(&self, k: usize) -> u64 {
        self.shards.iter().map(|s| s.0[k].swap(0, Relaxed)).sum()
    }
}

#[inline]
fn shard() -> usize {
    thread_local! {
        static MINE: Cell<usize> = const { Cell::new(usize::MAX) };
    }
    let mine = MINE.get();
    if mine != usize::MAX {
        return mine;
    }
    let given = give(on());
    MINE.set(given);
    given
}

#[cold]
fn give(on: bool) -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    if on {
        NEXT.fetch_add(1, Relaxed) & (SHARDS - 1)
    } else {
        0
    }
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_SPREAD_COUNTS").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "recording: draw and constant-view counters {} (KELVAROQ_SPREAD_COUNTS)",
            if on { "kept per thread, summed when read" } else { "shared by every thread" }
        );
        on
    })
}
