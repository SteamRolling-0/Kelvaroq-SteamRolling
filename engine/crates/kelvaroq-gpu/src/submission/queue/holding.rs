// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

pub(super) struct Holding {
    list: Mutex<Vec<usize>>,
    len: AtomicUsize,
}

pub(super) struct HoldingGuard<'a> {
    list: MutexGuard<'a, Vec<usize>>,
    len: &'a AtomicUsize,
}

impl Holding {
    pub(super) const fn new() -> Self {
        Self {
            list: Mutex::new(Vec::new()),
            len: AtomicUsize::new(0),
        }
    }

    pub(super) fn lock(&self) -> HoldingGuard<'_> {
        HoldingGuard {
            list: self.list.lock().unwrap_or_else(|e| e.into_inner()),
            len: &self.len,
        }
    }

    pub(super) fn try_lock(&self) -> Option<HoldingGuard<'_>> {
        self.list.try_lock().ok().map(|list| HoldingGuard {
            list,
            len: &self.len,
        })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.is_empty_as(published())
    }

    fn is_empty_as(&self, lock_free: bool) -> bool {
        if lock_free {
            self.len.load(Ordering::Acquire) == 0
        } else {
            self.lock().is_empty()
        }
    }
}

impl std::ops::Deref for HoldingGuard<'_> {
    type Target = Vec<usize>;

    fn deref(&self) -> &Vec<usize> {
        &self.list
    }
}

impl std::ops::DerefMut for HoldingGuard<'_> {
    fn deref_mut(&mut self) -> &mut Vec<usize> {
        &mut self.list
    }
}

impl Drop for HoldingGuard<'_> {
    fn drop(&mut self) {
        self.len.store(self.list.len(), Ordering::Release);
    }
}

fn published() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_HOLDING_LEN").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "queues: whether a queue holds work is {} (KELVAROQ_HOLDING_LEN)",
            if on { "read with no lock" } else { "read under the list's lock" }
        );
        on
    })
}
