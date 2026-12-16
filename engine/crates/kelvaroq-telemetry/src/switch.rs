// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::Ordering::Relaxed;

const NOT_ASKED: u8 = 0;
const ANSWER_OFF: u8 = 1;
const ANSWER_ON: u8 = 2;

pub(crate) struct Switch {
    variable: &'static str,
    turns_on: fn(&OsStr) -> bool,
    answer: AtomicU8,
}

impl Switch {
    pub(crate) const fn new(variable: &'static str, turns_on: fn(&OsStr) -> bool) -> Switch {
        Switch { variable, turns_on, answer: AtomicU8::new(NOT_ASKED) }
    }

    #[inline(always)]
    pub(crate) fn is_on(&self) -> bool {
        match self.answer.load(Relaxed) {
            NOT_ASKED => self.read_variable(),
            answer => answer == ANSWER_ON,
        }
    }

    #[cold]
    #[inline(never)]
    fn read_variable(&self) -> bool {
        let value = std::env::var_os(self.variable);
        let on = value.is_some_and(|value| (self.turns_on)(&value));
        let read = if on { ANSWER_ON } else { ANSWER_OFF };
        match self.answer.compare_exchange(NOT_ASKED, read, Relaxed, Relaxed) {
            Ok(_) => on,
            Err(stored) => stored == ANSWER_ON,
        }
    }
}
