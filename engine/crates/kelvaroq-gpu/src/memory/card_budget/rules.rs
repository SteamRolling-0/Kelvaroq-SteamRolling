// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const MARGIN_LEAST: u64 = 256 << 20;
pub(crate) const SMALL_UNDER: u64 = 7680 << 20;

fn floor_for(budget: u64, enabled: bool) -> u64 {
    if enabled && budget < SMALL_UNDER { 512 << 20 } else { MARGIN_LEAST }
}

pub(crate) fn margin_floor(budget: u64) -> u64 {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        flag_on(std::env::var("KELVAROQ_SMALL_CARD_ROOM").ok().as_deref())
    });
    floor_for(budget, *ON)
}

pub(crate) const MARGIN_PART: u64 = 32;
pub(crate) const RESERVE_LEAST: u64 = 256 << 20;
pub(crate) const RESERVE_MOST: u64 = 1 << 30;

pub(crate) fn figures(system: u64, used: u64, ballast: u64, emulated: u64, asked: u64) -> [u64; 3] {
    let (system, used) = (system.saturating_sub(ballast), used.saturating_sub(ballast));
    let system = match emulated {
        0 => system,
        n => system.min(n),
    };
    [if asked == 0 { system } else { system.min(asked) }, system, used]
}

pub(crate) fn target(budget: u64) -> u64 {
    budget.saturating_sub((budget / 16).max(margin_floor(budget)))
}

pub(crate) fn reserve(budget: u64) -> u64 {
    (budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
}

pub(crate) fn margin(budget: u64) -> u64 {
    (budget / MARGIN_PART).max(margin_floor(budget)).min(budget)
}

pub(crate) fn ceiling(budget: u64) -> u64 {
    budget - margin(budget)
}

pub(crate) fn optional_fits(used: u64, placed: u64, bytes: u64, budget: u64, margin: u64) -> bool {
    used.saturating_add(placed).saturating_add(bytes) <= budget.saturating_sub(margin)
}

pub(crate) fn place_ceiling(budget: u64) -> u64 {
    budget / 10 * 8
}

pub(crate) fn may_place(used: u64, placed: u64, bytes: u64, budget: u64, margin: u64) -> bool {
    used.saturating_add(placed).saturating_add(bytes) <= place_ceiling(budget)
        && optional_fits(used, placed, bytes, budget, margin)
}

pub(crate) const SPARSE_PCT: u64 = 25;

pub(crate) const EVACUATE_BYTES: u64 = 16 << 20;
pub(crate) const EVACUATE_MOVES: usize = 32;

// A pass's limits while the card is pressed (the VRAM trim's critical tier or above): the sparse heaps are
// emptied three times as fast, so the room they hold comes back before the card is past its ceiling. The copies
// are on the card, and a pass still stops at its time slice (`KELVAROQ_EVACUATION_SLICE_US`).
pub(crate) const EVACUATE_BYTES_PRESSED: u64 = 48 << 20;
pub(crate) const EVACUATE_MOVES_PRESSED: usize = 96;

pub(crate) fn evacuate_limits(pressed: bool) -> (u64, usize) {
    if pressed { (EVACUATE_BYTES_PRESSED, EVACUATE_MOVES_PRESSED) } else { (EVACUATE_BYTES, EVACUATE_MOVES) }
}

pub(crate) fn evacuate_fits(limits: (u64, usize), copied: u64, moves: usize, bytes: u64) -> bool {
    moves < limits.1 && copied.saturating_add(bytes) <= limits.0
}

pub(crate) fn evacuate_first<T: Copy>(heaps: &[(T, u64, u64)]) -> Option<T> {
    heaps.iter().filter(|h| sparse(h.1, h.2)).min_by_key(|h| h.1).map(|h| h.0)
}

pub(crate) fn sparse(live: u64, size: u64) -> bool {
    size > 0 && u128::from(live) * 100 <= u128::from(size) * u128::from(SPARSE_PCT)
}

pub(crate) fn claim(counter: &std::sync::atomic::AtomicU64, bytes: u64, fits: impl Fn(u64) -> bool) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    counter.fetch_update(Relaxed, Relaxed, |held| fits(held).then_some(held.saturating_add(bytes))).is_ok()
}

pub(crate) fn release(counter: &std::sync::atomic::AtomicU64, bytes: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let _ = counter.fetch_update(Relaxed, Relaxed, |held| Some(held.saturating_sub(bytes)));
}

pub(crate) fn may_grow(used: u64, grown: u64, bytes: u64, target: u64) -> bool {
    used + grown + bytes <= target
}

pub(crate) fn kept_asked(used: u64, reserve: u64, target: u64) -> u64 {
    (used + reserve).saturating_sub(target)
}

pub(crate) fn pressed(used: u64, target: u64, reserve: u64, was: bool) -> bool {
    if used > target {
        true
    } else if used + reserve < target {
        false
    } else {
        was
    }
}

pub(crate) fn hold_recent(used: u64, budget: u64, margin: u64) -> bool {
    used <= budget.saturating_sub(margin)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CapRule {
    Off,
    On,
    ByBudget,
}

pub(crate) const CAP_DEFAULT: CapRule = CapRule::On;

pub(crate) const GATE_SMALL_HEAP: u64 = 32 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grow {
    Fits,
    Small,
    Pc,
    Past,
}

pub(crate) fn gate_route(
    fits: bool,
    small_fits: bool,
    small_budget: bool,
    len: u64,
    geometry: bool,
    geometry_in_pc: bool,
) -> Grow {
    if fits {
        Grow::Fits
    } else if small_budget && len <= GATE_SMALL_HEAP && small_fits {
        Grow::Small
    } else if geometry && geometry_in_pc {
        Grow::Pc
    } else {
        Grow::Past
    }
}

pub(crate) const CAP_UNDER: u64 = 10_240 << 20;

pub(crate) const LEVELS_FROM: u64 = 7 << 30;

pub(crate) const LEVELS_DEFAULT: CapRule = CapRule::ByBudget;

pub(crate) fn levels_on(rule: CapRule, card: u64) -> bool {
    match rule {
        CapRule::Off => false,
        CapRule::On => true,
        CapRule::ByBudget => card >= LEVELS_FROM,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Top,
    Middle,
    Normal,
    Low,
    Minimum,
}

impl Level {
    pub(crate) fn priority(self) -> u32 {
        match self {
            Level::Top => 0xa001_0000,
            Level::Middle => 0x8c00_0000,
            Level::Normal => 0x7800_0000,
            Level::Low => 0x5000_0000,
            Level::Minimum => 0x2800_0000,
        }
    }
}

pub(crate) fn cold_heap(taken: u64, kept: u64, target: bool) -> bool {
    !target && taken > 0 && kept >= taken
}

pub(crate) const GRAIN_DEFAULT: CapRule = CapRule::ByBudget;

pub(crate) const GRAIN_BLOCKS: [u64; 5] = [32 << 20, 32 << 20, 8 << 20, 8 << 20, 16 << 20];

pub(crate) const WASTE_SLACK: u64 = 64 << 20;

pub(crate) fn waste_ok(held: u64, live: u64, block: u64) -> bool {
    held.saturating_add(block) <= live.saturating_mul(2).saturating_add(WASTE_SLACK)
}

pub(crate) fn cap_rule_of(value: Option<&str>, default: CapRule) -> CapRule {
    match value.map(str::trim) {
        Some("1") => CapRule::On,
        Some("0") => CapRule::Off,
        Some(v) if v.eq_ignore_ascii_case("auto") => CapRule::ByBudget,
        _ => default,
    }
}

pub(crate) fn flag_on(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(crate) fn heap_room(real_size: bool, block: u64, real: Option<u64>) -> u64 {
    if real_size { block.max(real.unwrap_or(0)) } else { block }
}

pub(crate) fn cap_on(rule: CapRule, budget: u64) -> bool {
    match rule {
        CapRule::Off => false,
        CapRule::On => true,
        CapRule::ByBudget => budget < CAP_UNDER,
    }
}

pub(crate) fn past_cap(used: u64, budget: u64) -> u64 {
    used.saturating_sub(ceiling(budget))
}

pub(crate) const DRAIN_ON_PCT: u64 = 90;
pub(crate) const DRAIN_OFF_PCT: u64 = 85;

pub(crate) fn drain_pressed(used: u64, budget: u64, was: bool) -> bool {
    if budget == 0 {
        return false;
    }
    let share = |pct: u64| (u128::from(budget) * u128::from(pct) / 100) as u64;
    if used >= share(DRAIN_ON_PCT) {
        true
    } else if used < share(DRAIN_OFF_PCT) {
        false
    } else {
        was
    }
}

pub(crate) fn drain_k(used: u64, budget: u64) -> usize {
    if used >= budget { 2 } else { 1 }
}

pub(crate) fn draining<T>(mut heaps: Vec<(u64, T)>, k: usize) -> Vec<T> {
    heaps.sort_by_key(|h| h.0);
    heaps.into_iter().take(k).map(|h| h.1).collect()
}

pub(crate) fn whole_heaps<T>(mut whole: Vec<(u64, T)>, asked: u64, block: u64) -> Vec<T> {
    whole.sort_by_key(|w| w.0);
    let mut freed = 0u64;
    let mut out = Vec::new();
    for (_, name) in whole {
        if freed >= asked {
            break;
        }
        freed = freed.saturating_add(block);
        out.push(name);
    }
    out
}
