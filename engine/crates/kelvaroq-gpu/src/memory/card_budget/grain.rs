// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{GRAIN_REFUSED, add, figures, rules};

fn grain_rule() -> rules::CapRule {
    static RULE: std::sync::OnceLock<rules::CapRule> = std::sync::OnceLock::new();
    *RULE.get_or_init(|| {
        rules::cap_rule_of(std::env::var("KELVAROQ_CARD_SMALL_GRAIN").ok().as_deref(), rules::GRAIN_DEFAULT)
    })
}

pub(super) static GRAIN_ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(crate) fn small_grain() -> bool {
    if let Some(&on) = GRAIN_ON.get() {
        return on;
    }
    let rule = grain_rule();
    let on = match rule {
        rules::CapRule::Off => false,
        rules::CapRule::On => true,
        rules::CapRule::ByBudget => match figures() {
            Some(f) => rules::cap_on(rule, f.budget),
            None => return false,
        },
    };
    *GRAIN_ON.get_or_init(|| {
        tracing::info!(
            on,
            "card memory: the small grain {} (KELVAROQ_CARD_SMALL_GRAIN: =1 on, =0 off, unset or =auto under a budget \
             of {} MB): heaps of placed buffers of 32 MB; the streamed textures' pools by size, heaps of 8 MB (up to 128 \
             KiB on 4 KiB, up to 1 MiB), 16 MB (up to 4 MiB), 32 MB (larger, and the targets), a larger texture a heap \
             of its own; a pool of small pieces makes a heap only while its heaps hold at most twice their live bytes and \
             64 MB, else the texture has a heap of its own",
            if on { "on" } else { "off" },
            rules::CAP_UNDER >> 20
        );
        on
    })
}

#[cfg(test)]
pub(crate) fn grain_unset_on_budget(budget: u64) -> bool {
    rules::cap_on(rules::GRAIN_DEFAULT, budget)
}

pub(crate) extern "C" fn waste_bound(held: u64, live: u64, block: u64) -> i32 {
    let ok = rules::waste_ok(held, live, block);
    if !ok {
        add(GRAIN_REFUSED, 1);
    }
    i32::from(ok)
}

pub(crate) use super::rules::GRAIN_BLOCKS;
