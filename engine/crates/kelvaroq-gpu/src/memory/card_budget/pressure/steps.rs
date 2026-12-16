// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[path = "steps/spill.rs"]
pub(crate) mod spill;

pub(crate) const CALM: u8 = 0;
pub(crate) const LOWER: u8 = 1;
pub(crate) const GIVE: u8 = 2;

pub(crate) const ARM_S: u32 = 2;
pub(crate) const GIVE_S: u32 = 7;
pub(crate) const EASE_S: u32 = 10;
pub(crate) const WARN_S: u32 = 5;
pub(crate) const MOVED_FULL: u64 = 128 << 20;
pub(crate) const MOVED_CALM: u64 = 64 << 20;
pub(crate) const CALM_GAP: u64 = 6;
pub(crate) const MARK_GAP: u64 = 4;
pub(crate) const COMMIT_LEAST_FREE: u64 = 2 << 30;
pub(crate) const SMALL_RAM: u64 = 24 << 30;
pub(crate) const COMMIT_RESERVE_SMALL: u64 = 3 << 30;

pub(crate) fn least_free(ram: u64, asked: Option<u64>) -> u64 {
    asked.unwrap_or(if ram > 0 && ram < SMALL_RAM { COMMIT_RESERVE_SMALL } else { COMMIT_LEAST_FREE })
}
pub(crate) const PAST_PCT: u64 = 98;
pub(crate) const PAST_GAP: u64 = 3;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Use {
    pub(crate) used: u64,
    pub(crate) kept: u64,
    pub(crate) budget: u64,
    pub(crate) moved: u64,
}

impl Use {
    pub(crate) fn demand(&self) -> u64 {
        self.used.saturating_sub(self.kept)
    }

    fn at(&self, bytes: u64, pct: u64) -> bool {
        bytes.saturating_mul(100) >= self.budget.saturating_mul(pct)
    }
}

pub(crate) fn full(u: &Use, pct: u64) -> bool {
    u.budget > 0
        && (u.at(u.demand(), pct)
            || u.at(u.used, PAST_PCT)
            || (u.moved >= MOVED_FULL && u.at(u.demand(), pct.saturating_sub(CALM_GAP))))
}

pub(crate) fn over(u: &Use) -> bool {
    u.budget > 0 && u.used >= u.budget
}

pub(crate) fn back_under(u: &Use, margin: u64) -> bool {
    u.budget == 0 || u.used <= u.budget.saturating_sub(margin)
}

pub(crate) fn over_goal(u: &Use, margin: u64) -> u64 {
    u.used.saturating_sub(u.budget.saturating_sub(margin))
}

pub(crate) fn cause(u: &Use, pct: u64, over: bool) -> &'static str {
    if over {
        "over the budget"
    } else if u.budget == 0 {
        "none"
    } else if u.at(u.demand(), pct) {
        "the demand at the threshold"
    } else if u.at(u.used, PAST_PCT) {
        "the whole use near the budget"
    } else if full(u, pct) {
        "memory moved out near the threshold"
    } else {
        "none"
    }
}

pub(crate) fn calm(u: &Use, pct: u64) -> bool {
    u.budget == 0
        || (!u.at(u.demand(), pct.saturating_sub(CALM_GAP))
            && !u.at(u.used, PAST_PCT - PAST_GAP)
            && u.moved < MOVED_CALM)
}

pub(crate) fn give_goal(demand: u64, budget: u64, pct: u64) -> u64 {
    demand.saturating_sub(budget / 100 * pct.saturating_sub(MARK_GAP))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Memory {
    pub(crate) total: u64,
    pub(crate) limit: u64,
    pub(crate) ram: u64,
    pub(crate) avail: u64,
}

pub(crate) const RAM_PCT: u64 = 95;
pub(crate) const AVAIL_LOW_PCT: u64 = 15;
pub(crate) const AVAIL_LEAST: u64 = 2 << 30;

pub(crate) fn commit_full(m: &Memory, pct: u64, least: u64) -> bool {
    let near_limit =
        m.limit > 0 && (m.total.saturating_mul(100) >= m.limit.saturating_mul(pct) || m.limit.saturating_sub(m.total) < least);
    let near_ram = m.ram > 0
        && m.total.saturating_mul(100) >= m.ram.saturating_mul(RAM_PCT)
        && (m.avail.saturating_mul(100) < m.ram.saturating_mul(AVAIL_LOW_PCT) || m.avail < AVAIL_LEAST);
    near_limit || near_ram
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Card {
    pub(crate) level: u8,
    pub(crate) over: bool,
    full_s: u32,
    not_full_s: u32,
    calm_s: u32,
    under_s: u32,
}

impl Card {
    pub(crate) const fn new() -> Card {
        Card { level: CALM, over: false, full_s: 0, not_full_s: 0, calm_s: 0, under_s: 0 }
    }

    pub(crate) fn second(&mut self, u: &Use, pct: u64, margin: u64) -> u8 {
        if full(u, pct) {
            self.full_s = self.full_s.saturating_add(1);
            self.not_full_s = 0;
        } else {
            self.full_s = 0;
            self.not_full_s = self.not_full_s.saturating_add(1);
        }
        self.calm_s = if calm(u, pct) { self.calm_s.saturating_add(1) } else { 0 };
        self.under_s = if over(u) { 0 } else { self.under_s.saturating_add(1) };
        self.over = if self.over { !(back_under(u, margin) || self.under_s >= EASE_S) } else { over(u) };
        self.level = if self.over {
            GIVE
        } else {
            match self.level {
                CALM if self.full_s >= ARM_S => LOWER,
                LOWER if self.full_s >= GIVE_S => GIVE,
                LOWER if self.calm_s >= EASE_S => CALM,
                GIVE if self.not_full_s >= EASE_S => LOWER,
                level => level,
            }
        };
        self.level
    }

    pub(crate) fn release_on_rise(&mut self, last: u64, u: &Use, pct: u64) -> bool {
        if last == 0 || last >= u.budget || full(u, pct) {
            return false;
        }
        *self = Self::new();
        true
    }

    pub(crate) fn over_at_once(&mut self, u: &Use) -> bool {
        if self.over || !over(u) {
            return false;
        }
        self.over = true;
        self.level = GIVE;
        true
    }

    pub(crate) fn warn(&self) -> bool {
        self.full_s >= WARN_S || self.over
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Commit {
    pub(crate) on: bool,
    full_s: u32,
    not_full_s: u32,
}

impl Commit {
    pub(crate) const fn new() -> Commit {
        Commit { on: false, full_s: 0, not_full_s: 0 }
    }

    pub(crate) fn second(&mut self, m: &Memory, pct: u64, least: u64) -> bool {
        if commit_full(m, pct, least) {
            self.full_s = self.full_s.saturating_add(1);
            self.not_full_s = 0;
        } else {
            self.full_s = 0;
            self.not_full_s = self.not_full_s.saturating_add(1);
        }
        self.on = if self.on { self.not_full_s < EASE_S } else { self.full_s >= ARM_S };
        self.on
    }

    pub(crate) fn warn(&self) -> bool {
        self.full_s >= WARN_S
    }
}
