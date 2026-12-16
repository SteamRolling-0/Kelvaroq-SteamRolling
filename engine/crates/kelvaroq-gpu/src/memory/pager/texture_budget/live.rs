// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub(crate) const ENGAGE_AFTER_S: u64 = 10;
pub(crate) const RETIRE_AFTER_S: u64 = 30;
pub(crate) const DWELL_S: u64 = 60;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked(std::env::var("KELVAROQ_STREAM_THIRD_LIVE").ok().as_deref()))
}

fn asked(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

#[derive(Clone, Copy, Debug)]
struct Held {
    fit: u64,
    refill: u64,
}

static HELD: OnceLock<Held> = OnceLock::new();

pub(super) fn hold(fit: u64, refill: u64) {
    let _ = HELD.set(Held { fit, refill });
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Watch {
    pub(crate) holds: bool,
    over_since: Option<u64>,
    room_since: Option<u64>,
    changed_at: Option<u64>,
}

impl Watch {
    pub(crate) fn step(
        &mut self,
        at_ms: u64,
        used: u64,
        budget: u64,
        reserve: u64,
        refill: u64,
    ) -> Option<bool> {
        let dwelt = self
            .changed_at
            .is_none_or(|t| at_ms >= t.saturating_add(DWELL_S * 1000));
        let (holding, since, wait_s) = if self.holds {
            let room = budget != 0 && used.saturating_add(refill).saturating_add(reserve) <= budget;
            self.over_since = None;
            (room, &mut self.room_since, RETIRE_AFTER_S)
        } else {
            let over = budget != 0 && used > budget;
            self.room_since = None;
            (over, &mut self.over_since, ENGAGE_AFTER_S)
        };
        if !holding {
            *since = None;
            return None;
        }
        let from = *since.get_or_insert(at_ms);
        if at_ms.saturating_sub(from) < wait_s * 1000 || !dwelt {
            return None;
        }
        *since = None;
        self.holds = !self.holds;
        self.changed_at = Some(at_ms);
        Some(self.holds)
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    holds: false,
    over_since: None,
    room_since: None,
    changed_at: None,
});
static START: OnceLock<Instant> = OnceLock::new();

pub(crate) fn second() {
    let Some(held) = HELD.get().copied() else {
        return;
    };
    let Some(f) = crate::memory::card_budget::figures() else {
        return;
    };
    let at = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let reserve = crate::memory::card_budget::Figures {
        budget: f.system,
        ..f
    }
    .reserve();
    let used = f
        .used
        .saturating_add(crate::memory::card_budget::pressure::spill());
    let mut w = WATCH
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let before = *w;
    let Some(holds) = w.step(at, used, f.system, reserve, held.refill) else {
        return;
    };
    if !crate::memory::pager::set_third_fit(holds.then_some(held.fit)) {
        *w = before;
        return;
    }
    let mb = |b: u64| b >> 20;
    if holds {
        tracing::info!(
            "texture streaming: the small card's target holds: the card's use {} MB past the \
             system's budget {} MB for {} s; the categories at {} MB of the pool's fit, {} MB \
             of them to come back (KELVAROQ_STREAM_THIRD_LIVE)",
            mb(used),
            mb(f.system),
            ENGAGE_AFTER_S,
            mb(held.fit),
            mb(held.refill)
        );
    } else {
        tracing::info!(
            "texture streaming: the small card's target lets go: the card's use {} MB leaves {} \
             MB under the system's budget {} MB for the categories and the reserve for {} s; the \
             categories the title's again (KELVAROQ_STREAM_THIRD_LIVE)",
            mb(used),
            mb(held.refill + reserve),
            mb(f.system),
            RETIRE_AFTER_S
        );
    }
}
