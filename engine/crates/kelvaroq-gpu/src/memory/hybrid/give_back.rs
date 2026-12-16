// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

pub(crate) const UNDER: u64 = 10 << 30;

fn switch() -> Option<bool> {
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = match std::env::var("KELVAROQ_CARD_GIVE_BACK").as_deref().map(str::trim) {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        };
        tracing::info!(
            under_mb = UNDER >> 20,
            "card give-back: {} (KELVAROQ_CARD_GIVE_BACK)",
            match asked {
                Some(true) => "on for the run",
                Some(false) => "off for the run",
                None => "off by default (=1 turns it on)",
            }
        );
        asked
    })
}

pub(crate) fn allowed() -> bool {
    switch() == Some(true)
}

pub(crate) fn tracks_pieces() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let wherever = std::env::var("KELVAROQ_CARD_TRACK_PIECES").as_deref().map(str::trim) != Ok("0");
        let on = tracks(switch(), crate::memory::card_budget::pressure::on(), wherever);
        tracing::info!(
            on,
            "card give-back: the streamed textures' pieces {} by heap, for the pass that empties whole heaps \
             (KELVAROQ_CARD_TRACK_PIECES{})",
            if on { "known" } else { "not known" },
            if wherever { ": wherever a pass may run" } else { "=0: with KELVAROQ_CARD_GIVE_BACK=1 only" }
        );
        on
    })
}

fn tracks(asked: Option<bool>, pressure: bool, wherever: bool) -> bool {
    asked == Some(true) || (wherever && asked != Some(false) && pressure)
}

fn on_for(budget: u64) -> bool {
    switch() == Some(true) && budget < UNDER
}

fn pressed_to_give() -> bool {
    switch() != Some(false)
        && (crate::memory::card_budget::pressure::giving() || crate::memory::card_budget::pressure::recover_bytes() > 0)
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn active() -> bool {
    ACTIVE.load(Relaxed)
}

pub(crate) static EMPTIED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn second() {
    let Some(f) = crate::memory::card_budget::figures() else { return };
    let was_active = ACTIVE.load(Relaxed);
    let gate_ask = if switch() == Some(false) { 0 } else { crate::memory::card_budget::pressure::take_ask() };
    let by_pressure = pressed_to_give() || gate_ask > 0;
    let active = (on_for(f.budget) && f.pressed(was_active)) || by_pressure;
    ACTIVE.store(active, Relaxed);
    let goal = if by_pressure {
        f.kept_asked().max(crate::memory::card_budget::pressure::give_goal(&f)).max(gate_ask)
    } else {
        f.kept_asked()
    };
    let [textures, textures_bytes, alike, alike_bytes, cold_textures] = if active {
        crate::textures::resource::give_back_pass(goal)
    } else {
        [0; 5]
    };
    let [moved, moved_bytes, lowered, cold_buffers] = if active {
        crate::memory::shadow::give_back_pass(goal.saturating_sub(textures_bytes))
    } else {
        [0; 4]
    };
    let [heaps_emptied, kept_dropped, emptied_bytes] = std::array::from_fn(|i| EMPTIED[i].swap(0, Relaxed));
    if crate::platform::compat::active() {
        let stalled = active && goal > 0 && textures == 0 && moved == 0 && heaps_emptied == 0;
        let reason = blocked(stalled, cold_textures, cold_buffers);
        static LAST: AtomicU64 = AtomicU64::new(Blocked::No as u64);
        if LAST.swap(reason as u64, Relaxed) != reason as u64 && reason != Blocked::No {
            tracing::info!(
                goal_mb = goal >> 20,
                cold_textures,
                cold_buffers,
                ?reason,
                "Host compatibility: no cold copy or whole heap released"
            );
        }
    }
    static LAST_HEAPS: AtomicU64 = AtomicU64::new(0);
    let (count, pooled) = crate::textures::heap::blocks().map_or((0, 0), |[count, pooled, _]| (count, pooled));
    let last = LAST_HEAPS.swap(pooled, Relaxed);
    if !(active || was_active) {
        return;
    }
    let mb = |b: u64| b >> 20;
    let [textures_total, textures_total_bytes] = crate::textures::resource::given_back();
    let [total, total_bytes] = crate::memory::shadow::given_back();
    let [cold, warm] = crate::memory::host_pools::cold_priorities();
    let [in_pc, in_pc_bytes] = crate::textures::heap::in_pc();
    tracing::info!(
        "card give-back: the use {} MB against a target of {} and a budget of {} ({}); title textures' host copies \
         filled from title memory on the card {} ({} MB), let go {} ({} MB), {} since the start ({} MB); title buffers' \
         copies moved to the PC's memory {} ({} MB), {} since the start ({} MB); cold copies still held given the \
         normal residency priority {} ({} since the start, {} given the high one back at a use); the streamed \
         textures' heaps {} ({} MB, {:+} MB in a second), {} emptied whole by dropping the {} kept mip textures they \
         held alone ({} MB); streamed textures made in the PC's memory for want of a heap on the card {} since the \
         start ({} MB)",
        mb(f.used),
        mb(f.target()),
        mb(f.budget),
        match (active, by_pressure) {
            (true, true) if crate::memory::card_budget::pressure::over() => {
                "over the budget (KELVAROQ_VRAM_FULL): giving back at once, down to the budget less its margin"
            }
            (true, true) => "nearly full (KELVAROQ_VRAM_FULL): giving back",
            (true, false) => "past the target: giving back",
            _ => "under the target",
        },
        alike,
        mb(alike_bytes),
        textures,
        mb(textures_bytes),
        textures_total,
        mb(textures_total_bytes),
        moved,
        mb(moved_bytes),
        total,
        mb(total_bytes),
        lowered,
        cold,
        warm,
        count,
        mb(pooled),
        (pooled as i64 - last as i64) / (1 << 20),
        heaps_emptied,
        kept_dropped,
        mb(emptied_bytes),
        in_pc,
        mb(in_pc_bytes),
    );
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Blocked {
    No,
    NoColdCandidates,
    HeldOrChanged,
}

fn blocked(stalled: bool, textures: u64, buffers: u64) -> Blocked {
    if !stalled {
        Blocked::No
    } else if textures == 0 && buffers == 0 {
        Blocked::NoColdCandidates
    } else {
        Blocked::HeldOrChanged
    }
}
