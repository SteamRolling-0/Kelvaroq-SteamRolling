// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Look<T> {
    Take(T),
    Gate,
    Again,
    End,
    Stop,
}

pub(super) struct Turn<'a, Q> {
    pub(super) queue: &'a Mutex<Q>,
    pub(super) available: &'a Condvar,
    pub(super) allowed: &'a AtomicUsize,
    pub(super) poll: Duration,
}

impl<Q> Turn<'_, Q> {
    pub(super) fn look<T>(
        &self,
        worker: usize,
        recheck: bool,
        mut ended: impl FnMut() -> Option<Look<T>>,
        mut pop: impl FnMut(&mut Q) -> Option<T>,
        queued: impl Fn(&Q) -> bool,
    ) -> Look<T> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(end) = ended() {
                return end;
            }
            if recheck && worker >= self.allowed.load(Ordering::Acquire) {
                if queued(&queue) {
                    self.available.notify_one();
                }
                return Look::Gate;
            }
            if let Some(item) = pop(&mut queue) {
                return Look::Take(item);
            }
            if recheck {
                let (woken, waited) =
                    self.available.wait_timeout(queue, self.poll).unwrap_or_else(PoisonError::into_inner);
                if waited.timed_out() {
                    return Look::Again;
                }
                queue = woken;
            } else {
                queue = self.available.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        }
    }
}
