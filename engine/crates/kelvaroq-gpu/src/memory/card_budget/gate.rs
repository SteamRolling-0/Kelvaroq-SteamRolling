// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

mod report;
pub(crate) use report::say as say_report;

use super::{CAP_CARD_HEAPS, CAP_SINCE, Figures, PAST_CAP, add, figures, look, rules};

pub(super) fn cap_rule() -> rules::CapRule {
    static RULE: std::sync::OnceLock<rules::CapRule> = std::sync::OnceLock::new();
    *RULE.get_or_init(|| {
        let rule = rules::cap_rule_of(std::env::var("KELVAROQ_CARD_GATE").ok().as_deref(), rules::CAP_DEFAULT);
        tracing::info!(
            "card memory: the growth gate {} (KELVAROQ_CARD_GATE: =1 on, =0 off, =auto under a budget of {} MB): every heap \
             the layer makes on the card asks first (the use, what all its heaps grew by since the frame's look and the \
             heap, at the target or under); past it, room in the heaps there are, the pressure's reaction asked at once \
             and the room looked for again, a heap of 32 MB under 10 GB, the PC's memory for the streamed textures (and \
             geometry's tiles unless KELVAROQ_CARD_CAP_GEOMETRY_PC=0), and the required alone past the target, counted; \
             past the budget less its margin, whole streamed heaps emptied instead of drops by age, the empty spares at \
             once",
            match rule {
                rules::CapRule::Off => "off",
                rules::CapRule::On => "on",
                rules::CapRule::ByBudget => "by the budget",
            },
            rules::CAP_UNDER >> 20
        );
        rule
    })
}

pub(crate) fn cap_may_hold() -> bool {
    cap_rule() != rules::CapRule::Off
}

pub(crate) fn gate_on() -> bool {
    cap_may_hold() && look(true).0.is_some_and(|f| rules::cap_on(cap_rule(), f.budget))
}

static TAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());

static PENDING: AtomicU64 = AtomicU64::new(0);

fn gate_figures() -> Option<(Figures, u64)> {
    if !cap_may_hold() {
        return None;
    }
    let (Some(f), at_look) = look(true) else { return None };
    if !rules::cap_on(cap_rule(), f.budget) {
        return None;
    }
    Some((f, crate::textures::heap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look))))
}

pub(crate) fn gate_take(bytes: u64) -> bool {
    let _one = TAKING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((f, textures)) = gate_figures() else {
        CAP_SINCE.fetch_add(bytes, Relaxed);
        return true;
    };
    let pending = PENDING.load(Relaxed);
    rules::claim(&CAP_SINCE, bytes, |since| {
        rules::may_grow(f.used, textures.saturating_add(since).saturating_add(pending), bytes, f.target())
    })
}

pub(crate) fn ungrow(bytes: u64) {
    rules::release(&CAP_SINCE, bytes);
}

pub(crate) struct Hold {
    counter: &'static AtomicU64,
    bytes: u64,
}

impl Hold {
    pub(crate) const fn none() -> Self {
        Self { counter: &PENDING, bytes: 0 }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        rules::release(self.counter, self.bytes);
    }
}

static PEAK_HELD: AtomicU64 = AtomicU64::new(0);

fn hold_in(counter: &'static AtomicU64, bytes: u64, fits: impl Fn(u64) -> bool) -> Option<Hold> {
    if !rules::claim(counter, bytes, fits) {
        return None;
    }
    PEAK_HELD.fetch_max(counter.load(Relaxed), Relaxed);
    Some(Hold { counter, bytes })
}

pub(crate) fn gate_hold(bytes: u64) -> Option<Hold> {
    let _one = TAKING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((f, textures)) = gate_figures() else { return Some(Hold::none()) };
    let since = CAP_SINCE.load(Relaxed);
    hold_in(&PENDING, bytes, |pending| {
        rules::may_grow(f.used, textures.saturating_add(since).saturating_add(pending), bytes, f.target())
    })
}

pub(crate) fn ceiling_room(bytes: u64) -> bool {
    gate_figures().is_none_or(|(f, textures)| {
        let grown = textures.saturating_add(CAP_SINCE.load(Relaxed)).saturating_add(PENDING.load(Relaxed));
        rules::may_grow(f.used, grown, bytes, rules::ceiling(f.budget))
    })
}

pub(crate) fn ceiling_hold(bytes: u64) -> Option<Hold> {
    let _one = TAKING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((f, textures)) = gate_figures() else { return Some(Hold::none()) };
    let grown = textures.saturating_add(CAP_SINCE.load(Relaxed));
    hold_at_ceiling(&PENDING, bytes, f.used, grown, rules::ceiling(f.budget))
}

fn hold_at_ceiling(counter: &'static AtomicU64, bytes: u64, used: u64, grown: u64, ceiling: u64) -> Option<Hold> {
    hold_in(counter, bytes, |held| rules::may_grow(used, grown.saturating_add(held), bytes, ceiling))
}

pub(crate) fn real_size_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = rules::flag_on(std::env::var("KELVAROQ_GATE_REAL_SIZE").ok().as_deref());
        tracing::info!(
            "card memory: the growth gate asks room by {} (KELVAROQ_GATE_REAL_SIZE: on, the texture's own size where it \
             has a heap of its own, and the room after a refusal held while the heap is made; =0, one pool heap, that \
             room not held)",
            if on { "the real size" } else { "the pool heap" }
        );
        on
    })
}

fn grown(bytes: u64) {
    CAP_SINCE.fetch_add(bytes, Relaxed);
}

pub(crate) fn held_at_gate() {
    add(PAST_CAP, 1);
}

pub(crate) fn past_target(bytes: u64) {
    add(CAP_CARD_HEAPS, 1);
    grown(bytes);
}

pub(crate) fn required_heap(bytes: u64) {
    if !gate_take(bytes) {
        held_at_gate();
        past_target(bytes);
    }
}

fn small_budget() -> bool {
    figures().is_some_and(|f| f.budget < rules::CAP_UNDER)
}

pub(crate) fn gate_route(fits: bool, small_fits: bool, len: u64, geometry: bool, geometry_in_pc: bool) -> rules::Grow {
    rules::gate_route(fits, small_fits, small_budget(), len, geometry, geometry_in_pc)
}

pub(crate) fn past_cap() -> bool {
    cap_may_hold()
        && figures().is_some_and(|f| rules::cap_on(cap_rule(), f.budget) && rules::past_cap(f.used, f.budget) > 0)
}

pub(crate) fn past_cap_bytes(f: &Figures) -> u64 {
    if rules::cap_on(cap_rule(), f.budget) { f.used.saturating_sub(f.target()) } else { 0 }
}

pub(crate) fn whole_heaps<T>(whole: Vec<(u64, T)>, asked: u64, block: u64) -> Vec<T> {
    rules::whole_heaps(whole, asked, block)
}
