// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

const PUBLISHED: usize = 16;

pub(super) struct KeptRanges {
    all: RwLock<Vec<(usize, usize)>>,
    published: [(AtomicUsize, AtomicUsize); PUBLISHED],
    count: AtomicUsize,
}

impl KeptRanges {
    pub(super) const fn new() -> Self {
        Self {
            all: RwLock::new(Vec::new()),
            published: [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; PUBLISHED],
            count: AtomicUsize::new(0),
        }
    }

    pub(super) fn add(&self, base: usize, len: usize) -> bool {
        let mut all = self.all.write().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|&(b, n)| b <= base && base + len <= b + n) {
            return false;
        }
        let at = all.len();
        all.push((base, len));
        if let Some((b, n)) = self.published.get(at) {
            b.store(base, Ordering::Relaxed);
            n.store(len, Ordering::Relaxed);
        }
        self.count.store(all.len(), Ordering::Release);
        true
    }

    pub(super) fn any(&self) -> bool {
        self.count.load(Ordering::Relaxed) != 0
    }

    #[inline]
    pub(super) fn any_where(&self, hit: impl Fn(usize, usize) -> bool) -> bool {
        self.any_where_as(free(), hit)
    }

    #[inline]
    fn any_where_as(&self, lock_free: bool, hit: impl Fn(usize, usize) -> bool) -> bool {
        let count = self.count.load(Ordering::Acquire);
        if count == 0 {
            return false;
        }
        if !lock_free {
            return self.locked_any_where(0, hit);
        }
        let shown = count.min(PUBLISHED);
        for (b, n) in &self.published[..shown] {
            if hit(b.load(Ordering::Relaxed), n.load(Ordering::Relaxed)) {
                return true;
            }
        }
        count > PUBLISHED && self.locked_any_where(PUBLISHED, hit)
    }

    #[cold]
    fn locked_any_where(&self, from: usize, hit: impl Fn(usize, usize) -> bool) -> bool {
        let all = self.all.read().unwrap_or_else(|e| e.into_inner());
        all.iter().skip(from).any(|&(b, n)| hit(b, n))
    }

    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(super) fn read(&self) -> std::sync::RwLockReadGuard<'_, Vec<(usize, usize)>> {
        self.all.read().unwrap_or_else(|e| e.into_inner())
    }
}

fn free() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_KEPT_RANGES_FREE").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "title heaps: asks about their ranges {} (KELVAROQ_KEPT_RANGES_FREE)",
            if on { "read the published ranges with no lock" } else { "take the read lock" }
        );
        on
    })
}
