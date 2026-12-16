// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering::Relaxed;

use super::{DRAIN_LOOKS, Figures, add, rules};

pub(super) fn whole_heaps_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_CARD_WHOLE_HEAPS").as_deref().map(str::trim) == Ok("1");
        tracing::info!(
            on,
            "card memory: whole heaps given back (KELVAROQ_CARD_WHOLE_HEAPS{}): from {} % of the budget until under {} %, \
             the 1 or 2 streamed heaps with the fewest bytes taken are drained (a new texture looks at them last, their \
             kept mip textures go first, a heap left empty goes back at once) and the kept textures are dropped by heap, \
             not by age",
            if on { "=1" } else { ": off, =1 turns it on" },
            rules::DRAIN_ON_PCT,
            rules::DRAIN_OFF_PCT
        );
        on
    })
}

static DRAINING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn drain(f: &Figures) -> usize {
    if !whole_heaps_on() {
        return 0;
    }
    let on = rules::drain_pressed(f.used, f.budget, DRAINING.load(Relaxed));
    DRAINING.store(on, Relaxed);
    if on {
        add(DRAIN_LOOKS, 1);
        rules::drain_k(f.used, f.budget)
    } else {
        0
    }
}

pub(crate) fn draining<T>(heaps: Vec<(u64, T)>, k: usize) -> Vec<T> {
    rules::draining(heaps, k)
}
