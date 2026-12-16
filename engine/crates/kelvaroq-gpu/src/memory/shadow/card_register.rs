// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub(super) struct Register<T> {
    copies: Mutex<Vec<Weak<T>>>,
}

impl<T> Register<T> {
    pub(super) const fn new() -> Self {
        Self {
            copies: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Vec<Weak<T>>> {
        self.copies.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn enlist(&self, copy: &Arc<T>) -> Enlistment<'_, T> {
        let copy = Arc::downgrade(copy);
        self.lock().push(copy.clone());
        Enlistment {
            register: self,
            copy: Some(copy),
        }
    }
}

#[must_use]
pub(super) struct Enlistment<'a, T> {
    register: &'a Register<T>,
    copy: Option<Weak<T>>,
}

impl<T> Enlistment<'_, T> {
    pub(super) fn keep(mut self) {
        self.copy = None;
    }
}

impl<T> Drop for Enlistment<'_, T> {
    fn drop(&mut self) {
        let Some(copy) = self.copy.take() else {
            return;
        };
        let mut copies = self.register.lock();
        if let Some(at) = copies.iter().rposition(|w| w.ptr_eq(&copy)) {
            copies.swap_remove(at);
        }
    }
}
