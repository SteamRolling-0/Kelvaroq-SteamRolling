// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{
    AtomicU8,
    Ordering::{AcqRel, Acquire},
};

pub(super) const AMD: u32 = 0x1002;

pub(super) fn opt_in(value: Option<&str>) -> bool {
    value.is_some_and(|s| s.trim() == "1")
}

pub(super) fn compatible(requested: bool, vendor: impl FnOnce() -> u32) -> bool {
    requested && vendor() == AMD
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Bypassed,
    Unavailable,
    Pending,
    Off,
    Paused,
    On,
    Failed,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::Bypassed => "bypassed",
            Self::Unavailable => "unavailable",
            Self::Pending => "pending",
            Self::Off => "off",
            Self::Paused => "paused",
            Self::On => "on",
            Self::Failed => "failed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Bypassed => "menu.antilag.bypassed",
            Self::Unavailable => "unknown",
            Self::Pending => "menu.antilag.pending",
            Self::Off => "off",
            Self::Paused => "menu.antilag.paused",
            Self::On => "on",
            Self::Failed => "menu.antilag.failed",
        }
    }

    pub fn locked(self) -> bool {
        matches!(self, Self::Bypassed | Self::Unavailable | Self::Failed)
    }
}

const PENDING: u8 = 0;
const OFF: u8 = 1;
const PAUSED: u8 = 2;
const ON: u8 = 3;
const FAILED: u8 = 4;
const STOPPED: u8 = 5;

pub(super) struct Session(AtomicU8);

impl Session {
    pub const fn new() -> Self {
        Self(AtomicU8::new(PENDING))
    }

    pub fn state(&self) -> State {
        match self.0.load(Acquire) {
            PENDING => State::Pending,
            OFF => State::Off,
            PAUSED => State::Paused,
            ON => State::On,
            _ => State::Failed,
        }
    }

    pub fn input(
        &self,
        asked: bool,
        xell: bool,
        update: impl FnOnce(bool) -> i32,
    ) -> Result<(), i32> {
        let before = self.0.load(Acquire);
        if before == STOPPED {
            return Ok(());
        }
        let next = if before == FAILED {
            STOPPED
        } else if !asked {
            OFF
        } else if xell {
            PAUSED
        } else {
            ON
        };
        let mut expected = before;
        if before == ON && next != ON {
            if self
                .0
                .compare_exchange(ON, PENDING, AcqRel, Acquire)
                .is_err()
            {
                return Ok(());
            }
            expected = PENDING;
        }
        if next == ON || before == ON || before == FAILED {
            let code = update(next == ON);
            if code != 0 {
                self.0
                    .swap(if next == ON { FAILED } else { STOPPED }, AcqRel);
                return Err(code);
            }
        }
        let _ = self.0.compare_exchange(expected, next, AcqRel, Acquire);
        Ok(())
    }

    pub fn signal(&self, call: impl FnOnce() -> i32) -> Result<(), i32> {
        if self.state() == State::On {
            self.check(call())?;
        }
        Ok(())
    }

    pub fn proxy(
        &self,
        generating: bool,
        end: impl FnOnce() -> i32,
        give: impl FnOnce(bool) -> i32,
    ) -> Result<(), i32> {
        let enabled = generating && self.state() == State::On;
        let rendered = if enabled { self.signal(end) } else { Ok(()) };
        let attached = self.check(give(enabled && self.state() == State::On));
        rendered.and(attached)
    }

    fn check(&self, code: i32) -> Result<(), i32> {
        if code == 0 {
            return Ok(());
        }
        let _ = self
            .0
            .fetch_update(AcqRel, Acquire, |state| (state < FAILED).then_some(FAILED));
        Err(code)
    }
}
