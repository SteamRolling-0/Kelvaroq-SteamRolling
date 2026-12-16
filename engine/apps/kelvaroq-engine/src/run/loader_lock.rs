// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Condvar, Mutex, PoisonError};
use std::thread::ThreadId;

#[derive(Default)]
pub(super) struct LoaderLock {
    owner: Mutex<Owner>,
    released: Condvar,
}

#[derive(Default)]
struct Owner {
    thread: Option<ThreadId>,
    holds: usize,
}

impl LoaderLock {
    pub(super) fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        {
            let owner = self.owner.lock().unwrap_or_else(PoisonError::into_inner);
            let held_elsewhere = |owner: &mut Owner| owner.thread.is_some_and(|it| it != me);
            let mut owner = self
                .released
                .wait_while(owner, held_elsewhere)
                .unwrap_or_else(PoisonError::into_inner);
            owner.thread = Some(me);
            owner.holds += 1;
        }
        let result = f();
        let mut owner = self.owner.lock().unwrap_or_else(PoisonError::into_inner);
        owner.holds -= 1;
        if owner.holds == 0 {
            owner.thread = None;
            drop(owner);
            self.released.notify_one();
        }
        result
    }
}
