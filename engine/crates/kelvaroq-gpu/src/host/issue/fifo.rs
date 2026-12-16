// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

struct State<T> {
    calls: VecDeque<(T, Instant)>,
    asleep: bool,
    waiting: usize,
    deepest: usize,
}

pub(crate) struct Line<T> {
    state: Mutex<State<T>>,
    moved: Condvar,
    ran_cv: Condvar,
    put: AtomicU64,
    done: AtomicU64,
    most: usize,
}

impl<T> Line<T> {
    pub(crate) const fn new(most: usize) -> Line<T> {
        Line {
            state: Mutex::new(State { calls: VecDeque::new(), asleep: false, waiting: 0, deepest: 0 }),
            moved: Condvar::new(),
            ran_cv: Condvar::new(),
            put: AtomicU64::new(0),
            done: AtomicU64::new(0),
            most: if most == 0 { 1 } else { most },
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn put(&self, call: T) -> Duration {
        let mut state = self.lock();
        let mut waited = Duration::ZERO;
        if state.calls.len() >= self.most {
            let began = Instant::now();
            state.waiting += 1;
            while state.calls.len() >= self.most {
                state = self.ran_cv.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            state.waiting -= 1;
            waited = began.elapsed();
        }
        state.calls.push_back((call, Instant::now()));
        state.deepest = state.deepest.max(state.calls.len());
        self.put.fetch_add(1, Ordering::Release);
        if state.asleep {
            state.asleep = false;
            self.moved.notify_one();
        }
        waited
    }

    pub(crate) fn put_count(&self) -> u64 {
        self.put.load(Ordering::Acquire)
    }

    pub(crate) fn done_count(&self) -> u64 {
        self.done.load(Ordering::Acquire)
    }

    pub(crate) fn drain(&self) -> Option<Duration> {
        self.drain_through(self.put_count())
    }

    pub(super) fn drain_through(&self, target: u64) -> Option<Duration> {
        if self.done_count() >= target {
            return None;
        }
        let began = Instant::now();
        let mut state = self.lock();
        state.waiting += 1;
        while self.done.load(Ordering::Acquire) < target {
            state = self.ran_cv.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.waiting -= 1;
        Some(began.elapsed())
    }

    pub(crate) fn take(&self, into: &mut Vec<(T, Instant)>, spin: Duration) {
        let taken = self.done_count() + into.len() as u64;
        if self.put_count() <= taken && !spin.is_zero() {
            let until = Instant::now() + spin;
            while self.put_count() <= taken && Instant::now() < until {
                std::hint::spin_loop();
            }
        }
        let mut state = self.lock();
        while state.calls.is_empty() {
            state.asleep = true;
            state = self.moved.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.asleep = false;
        into.extend(state.calls.drain(..));
    }

    pub(crate) fn ran(&self, n: usize) {
        if n == 0 {
            return;
        }
        let state = self.lock();
        self.done.fetch_add(n as u64, Ordering::Release);
        if state.waiting > 0 {
            self.ran_cv.notify_all();
        }
    }

    pub(crate) fn deepest(&self) -> usize {
        let mut state = self.lock();
        let deepest = state.deepest;
        state.deepest = state.calls.len();
        deepest
    }
}
