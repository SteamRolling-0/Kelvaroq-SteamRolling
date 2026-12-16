// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed, Ordering::SeqCst};

use super::{ASKED, DECIDED, Effect, decide, names, switch};

const CHANGED: u8 = 0x80;

pub(super) struct Live {
    allowed: AtomicBool,
    asked: AtomicBool,
    in_force: AtomicU8,
}

impl Live {
    pub(super) const fn new() -> Live {
        Live {
            allowed: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            in_force: AtomicU8::new(0),
        }
    }

    pub(super) fn follow(&self, wanted: &AtomicU8, effect: Effect, kept: bool) {
        if !self.allowed.load(Relaxed) {
            return;
        }
        let was = if kept {
            wanted.fetch_and(!effect.bit(), SeqCst)
        } else {
            wanted.fetch_or(effect.bit(), SeqCst)
        };
        if (was & effect.bit() == 0) != kept {
            self.asked.store(true, SeqCst);
        }
    }

    pub(super) fn presented(
        &self,
        wanted: &AtomicU8,
        start: impl FnOnce() -> Option<u8>,
        switch: impl Fn(Effect) -> Option<bool>,
    ) -> Option<(u8, u8)> {
        if !self.asked.load(Relaxed) {
            return None;
        }
        let start = start()?;
        self.asked.store(false, SeqCst);
        let out = decide(wanted.load(SeqCst), switch);
        let now = if out == start { 0 } else { CHANGED | out };
        let was = self.in_force.swap(now, Relaxed);
        (was != now).then_some((was, now))
    }

    fn in_force(&self) -> u8 {
        self.in_force.load(Relaxed)
    }
}

static LIVE: Live = Live::new();

pub fn allow_live() {
    LIVE.allowed.store(true, Relaxed);
}

pub fn live() -> bool {
    LIVE.allowed.load(Relaxed)
}

pub fn follow(effect: Effect, kept: bool) {
    LIVE.follow(&ASKED, effect, kept);
}

pub(crate) fn presented() {
    let Some((was, now)) = LIVE.presented(&ASKED, || DECIDED.get().copied(), switch) else {
        return;
    };
    tracing::info!(
        before = %names(left_out_by(was)),
        after = %names(left_out_by(now)),
        start = now == 0,
        "screen effects: changed while the title runs, taken by the lists it begins from this present on"
    );
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_IN_FORCE: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn in_force() -> u8 {
    #[cfg(test)]
    if let Some(v) = TEST_IN_FORCE.get() {
        return v;
    }
    LIVE.in_force()
}

pub(crate) fn left_out_by(in_force: u8) -> u8 {
    if in_force & CHANGED == 0 {
        super::left_out()
    } else {
        in_force & !CHANGED
    }
}

#[cfg(test)]
pub(crate) fn in_force_of(out: u8, start: u8) -> u8 {
    if out == start { 0 } else { CHANGED | out }
}
