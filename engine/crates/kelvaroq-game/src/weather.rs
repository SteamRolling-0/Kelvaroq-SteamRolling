// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::hooks::GuestFunction;

pub const AFTER_SAVE: i64 = 10 * 60;

pub const WHOLE_DAY: i64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy)]
pub struct Pin {
    pub rva: usize,
    pub bytes: &'static [u8],
    pub disp_at: usize,
    pub names: usize,
}

impl Pin {
    pub fn resolves(&self) -> Option<usize> {
        let disp = self.bytes.get(self.disp_at..self.disp_at + 4)?;
        let disp = i32::from_le_bytes(disp.try_into().ok()?);
        (self.rva + self.bytes.len()).checked_add_signed(disp as isize)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TitleWeather {
    pub update: GuestFunction,
    pub hold_elapsed: GuestFunction,
    pub drop_persistent: GuestFunction,
    pub drop_forced: GuestFunction,
    pub clock: usize,
    pub forced: usize,
    pub frozen: usize,
    pub hold_until: usize,
    pub timed_target: usize,
    pub scripted: usize,
    pub dynamic_off: usize,
    pub pins: &'static [Pin],
    pub save_slots: &'static str,
}

impl TitleWeather {
    pub fn functions(&self) -> [&GuestFunction; 4] {
        [
            &self.update,
            &self.hold_elapsed,
            &self.drop_persistent,
            &self.drop_forced,
        ]
    }
}

pub fn game_seconds(clock: &[u8; 32]) -> i64 {
    let field = |at: usize| {
        i64::from(i32::from_le_bytes(
            clock[at..at + 4].try_into().unwrap_or_default(),
        ))
    };
    let days = days_since_1970(field(0xC), field(0x8) + 1, field(0x4));
    days * 86_400 + field(0x10) * 3_600 + field(0x14) * 60 + field(0x18)
}

fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_era_days - 719_468
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lock {
    pub forced: Option<u32>,
    pub frozen: bool,
}

impl Lock {
    pub fn of(forced: i32, frozen: u8) -> Option<Lock> {
        let lock = Lock {
            forced: u32::try_from(forced).ok(),
            frozen: frozen != 0,
        };
        (lock.forced.is_some() || lock.frozen).then_some(lock)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub now: i64,
    pub lock: Option<Lock>,
    pub moving: bool,
    pub blending: bool,
    pub saves: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    AfterSave,
    WholeDay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Release {
    pub lock: Lock,
    pub why: Why,
    pub held: i64,
}

#[derive(Debug, Clone, Copy)]
struct Held {
    lock: Lock,
    since: i64,
    saved_at: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Watch {
    held: Option<Held>,
    last: Option<i64>,
    saves: Option<u64>,
}

impl Watch {
    pub const fn new() -> Watch {
        Watch {
            held: None,
            last: None,
            saves: None,
        }
    }

    pub fn sample(&mut self, s: Sample) -> Option<Release> {
        let saved = self.saves.is_some_and(|before| s.saves != before);
        self.saves = Some(s.saves);
        let went_back = self.last.is_some_and(|last| s.now < last);
        self.last = Some(s.now);
        let Some(lock) = s.lock else {
            self.held = None;
            return None;
        };
        let held = match &mut self.held {
            Some(held) if held.lock == lock && !went_back && !s.blending => held,
            slot => slot.insert(Held {
                lock,
                since: s.now,
                saved_at: None,
            }),
        };
        if saved && held.saved_at.is_none() {
            held.saved_at = Some(s.now);
        }
        let why = if held.saved_at.is_some_and(|at| s.now - at >= AFTER_SAVE) {
            Why::AfterSave
        } else if s.now - held.since >= WHOLE_DAY {
            Why::WholeDay
        } else {
            return None;
        };
        if s.moving {
            return None;
        }
        let release = Release {
            lock,
            why,
            held: s.now - held.since,
        };
        self.held = None;
        Some(release)
    }
}
