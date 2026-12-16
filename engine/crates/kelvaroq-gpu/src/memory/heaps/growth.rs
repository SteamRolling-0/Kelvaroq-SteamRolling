// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::activity::Activity;

pub(super) const BUDGET: Duration = Duration::from_micros(200);

fn requested(value: Option<&str>) -> bool {
    value == Some("1")
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var("KELVAROQ_UPLOAD_HEAP_JOIN").ok().as_deref()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    Immediate,
    Unlocked,
}

#[derive(Default)]
pub(super) struct Gate {
    generation: AtomicU64,
}

thread_local! {
    static CREATING: Cell<bool> = const { Cell::new(false) };
}

struct Owner<'a>(&'a Gate);

impl Drop for Owner<'_> {
    fn drop(&mut self) {
        CREATING.set(false);
        self.0.generation.fetch_add(1, Ordering::Release);
    }
}

trait Clock {
    fn elapsed(&self) -> Duration;
    fn pause(&mut self);
}

impl Clock for Instant {
    fn elapsed(&self) -> Duration {
        Instant::elapsed(self)
    }

    fn pause(&mut self) {
        std::hint::spin_loop();
    }
}

pub(super) enum Probe<T> {
    Cut(T),
    Refused,
    Full,
}

impl Gate {
    pub(super) fn upload<T>(
        &self,
        wait: Wait,
        activity: &Activity,
        probe: impl FnMut() -> Probe<T>,
        make: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        #[cfg(test)]
        if let Some((meeting, id)) = tests::schedule() {
            meeting.arrive(id, None);
            return self.resolve(
                wait,
                activity,
                || tests::Frozen::new(&meeting, id),
                probe,
                || {
                    meeting.arrive(id, Some(true));
                    make()
                },
            );
        }
        self.resolve(wait, activity, Instant::now, probe, make)
    }

    fn resolve<T, C: Clock>(
        &self,
        wait: Wait,
        activity: &Activity,
        clock: impl Fn() -> C,
        mut probe: impl FnMut() -> Probe<T>,
        make: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        let mut retry = || match probe() {
            Probe::Cut(piece) => {
                activity.retry_hit();
                Some(Some(piece))
            }
            Probe::Refused => Some(None),
            Probe::Full => None,
        };
        if CREATING.get() {
            return retry().unwrap_or_else(|| activity.bypass(true));
        }
        let mut timer: Option<C> = None;
        loop {
            let generation = self.generation.load(Ordering::Acquire);
            if let Some(t) = &timer {
                let elapsed = t.elapsed();
                if elapsed >= BUDGET {
                    activity.waited(elapsed, true);
                    return retry().flatten();
                }
            }
            if generation & 1 == 0
                && self
                    .generation
                    .compare_exchange(
                        generation,
                        generation.wrapping_add(1),
                        Ordering::Acquire,
                        Ordering::Acquire,
                    )
                    .is_ok()
            {
                CREATING.set(true);
                let owner = Owner(self);
                let waited = timer.map(|t| t.elapsed());
                let expired = waited.is_some_and(|elapsed| elapsed >= BUDGET);
                let found = retry();
                let result = if expired {
                    found.flatten()
                } else {
                    found.unwrap_or_else(make)
                };
                drop(owner);
                if let Some(elapsed) = waited {
                    activity.waited(elapsed, expired);
                }
                return result;
            }
            if wait == Wait::Immediate {
                return retry().unwrap_or_else(|| activity.bypass(false));
            }
            let t = timer.get_or_insert_with(&clock);
            while self.generation.load(Ordering::Acquire) == generation && t.elapsed() < BUDGET {
                t.pause();
            }
            let elapsed = t.elapsed();
            let found = retry();
            if found.is_some() || elapsed >= BUDGET {
                activity.waited(elapsed, elapsed >= BUDGET);
                return found.flatten();
            }
        }
    }
}
