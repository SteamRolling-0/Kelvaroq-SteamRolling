// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};

pub(super) const STRIPES: usize = 64;

pub(super) struct MadeKeys {
    keys: Box<[AtomicU64]>,
    stripes: Box<[Mutex<()>]>,
    finished: Box<[AtomicU64]>,
    stale: u64,
}

pub(super) struct MadeGuard<'a> {
    _held: MutexGuard<'a, ()>,
    owner: &'a MadeKeys,
    stripe: usize,
    first: Option<usize>,
    more: Vec<usize>,
}

impl MadeKeys {
    pub(super) fn new(count: usize, stale: u64) -> Self {
        let stripes = stripe_count(
            count,
            stripes_on(),
            crate::submission::draw::stand_enabled(),
        );
        Self::with_stripes(count, stale, stripes)
    }

    pub(super) fn with_stripes(count: usize, stale: u64, stripes: usize) -> Self {
        Self {
            keys: (0..count).map(|_| AtomicU64::new(0)).collect(),
            stripes: (0..stripes.max(1)).map(|_| Mutex::new(())).collect(),
            finished: (0..count).map(|_| AtomicU64::new(0)).collect(),
            stale,
        }
    }

    #[inline]
    pub(super) fn stripe_of(&self, index: usize) -> usize {
        if index < self.stripes.len() {
            index
        } else {
            index % self.stripes.len()
        }
    }

    pub(super) fn lock(&self, index: usize) -> MadeGuard<'_> {
        let stripe = self.stripe_of(index);
        self.guard(
            stripe,
            crate::diag::lock_waits::lock(
                crate::diag::lock_waits::Lock::ViewHeap,
                &self.stripes[stripe],
            ),
        )
    }

    pub(super) fn try_lock(&self, index: usize) -> Result<MadeGuard<'_>, TryLockError<()>> {
        let stripe = self.stripe_of(index);
        match self.stripes[stripe].try_lock() {
            Ok(held) => Ok(self.guard(stripe, held)),
            Err(TryLockError::Poisoned(e)) => Ok(self.guard(stripe, e.into_inner())),
            Err(TryLockError::WouldBlock) => Err(TryLockError::WouldBlock),
        }
    }

    fn guard<'a>(&'a self, stripe: usize, held: MutexGuard<'a, ()>) -> MadeGuard<'a> {
        MadeGuard {
            _held: held,
            owner: self,
            stripe,
            first: None,
            more: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn finished(&self, index: usize, key: u64) -> bool {
        on() && self.finished_now(index, key)
    }

    fn finished_now(&self, index: usize, key: u64) -> bool {
        key != 0
            && self
                .finished
                .get(index)
                .is_some_and(|k| k.load(Ordering::Acquire) == key)
    }
}

impl MadeGuard<'_> {
    fn owns(&self, index: usize) -> bool {
        self.owner.stripe_of(index) == self.stripe
    }

    pub(super) fn get(&self, index: usize) -> Option<u64> {
        debug_assert!(
            self.owns(index),
            "slot {index} read under the lock of another stripe"
        );
        self.owner
            .keys
            .get(index)
            .map(|k| k.load(Ordering::Relaxed))
    }

    pub(super) fn key(&self, index: usize) -> u64 {
        self.get(index).unwrap_or(0)
    }

    pub(super) fn set(&mut self, index: usize, key: u64) {
        debug_assert!(
            self.owns(index),
            "slot {index} written under the lock of another stripe"
        );
        let Some(at) = self.owner.keys.get(index) else {
            return;
        };
        self.owner.finished[index].store(0, Ordering::Release);
        at.store(key, Ordering::Relaxed);
        match self.first {
            None => self.first = Some(index),
            Some(first) if first == index || self.more.contains(&index) => {}
            Some(_) => self.more.push(index),
        }
    }

    pub(super) fn take(&mut self, index: usize) -> Option<u64> {
        let key = self.get(index)?;
        self.set(index, 0);
        Some(key)
    }
}

impl Drop for MadeGuard<'_> {
    fn drop(&mut self) {
        for &index in self.first.iter().chain(&self.more) {
            let key = self.owner.keys[index].load(Ordering::Relaxed);
            if key != 0 && key != self.owner.stale {
                self.owner.finished[index].store(key, Ordering::Release);
            }
        }
    }
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_MADE_FINISHED").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "view heaps: a draw binding a slot made from its record {} (KELVAROQ_MADE_FINISHED)",
            if on { "takes no lock" } else { "takes the heap's lock" }
        );
        on
    })
}

fn stripe_count(count: usize, striped: bool, independent: bool) -> usize {
    match (striped, independent) {
        (false, _) => 1,
        (true, false) => STRIPES,
        (true, true) => count.max(1),
    }
}

fn stripes_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_VIEW_HEAP_STRIPES").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "view heaps: builds of a slot wait for {} (KELVAROQ_VIEW_HEAP_STRIPES)",
            if on { "those of the slots of its stripe alone" } else { "those of every slot of the heap" }
        );
        on
    })
}
