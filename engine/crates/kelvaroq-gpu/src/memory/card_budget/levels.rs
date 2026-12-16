// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::rules;
use crate::memory::host_pools::Pool;

pub(crate) use super::rules::Level;

pub(super) static LEVELS_ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(crate) fn levels_on() -> bool {
    if let Some(&on) = LEVELS_ON.get() {
        return on;
    }
    let rule =
        rules::cap_rule_of(std::env::var("KELVAROQ_CARD_RESIDENCY_LEVELS").ok().as_deref(), rules::LEVELS_DEFAULT);
    let own = crate::host::dedicated_memory();
    if rule == rules::CapRule::ByBudget && own == 0 {
        return false;
    }
    let emulated = crate::memory::ballast::emulated();
    let card = if emulated > 0 { own.min(emulated) } else { own };
    let on = crate::memory::hybrid::residency_priority() && rules::levels_on(rule, card);
    *LEVELS_ON.get_or_init(|| {
        tracing::info!(
            on,
            card_mb = card >> 20,
            "card memory: the residency levels {} (KELVAROQ_CARD_RESIDENCY_LEVELS: =1 on, =0 off, unset or =auto on a card \
             of {} MB of its own or more): past the card's room the system moves first the cold copies (minimum), then \
             the streamed heaps drained (low), the streamed textures (normal), the buffers (geometry, ray tracing, the \
             fed graphics heap, the copies, binding, the heaps of placed buffers: between normal and high), and last \
             the targets (the texture objects, the alias pool, frame generation, the sharpening: high){}",
            if on { "on" } else { "off" },
            rules::LEVELS_FROM >> 20,
            if crate::memory::hybrid::residency_priority() { "" } else { "; off with KELVAROQ_RESIDENCY_PRIORITY=0" }
        );
        on
    })
}

pub(super) static TIERS_ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(crate) fn tiers_on() -> bool {
    if let Some(&on) = TIERS_ON.get() {
        return on;
    }
    let levels = levels_on();
    if LEVELS_ON.get().is_none() {
        return false;
    }
    let asked = rules::flag_on(std::env::var("KELVAROQ_RESIDENCY_TIERS").ok().as_deref());
    *TIERS_ON.get_or_init(|| {
        let on = asked && levels;
        tracing::info!(
            on,
            "card memory: the residency tiers {} (KELVAROQ_RESIDENCY_TIERS: =0 as test.37, unset or =1 on with the \
             residency levels{}): a streamed heap whose pieces are all kept mip textures goes low, under the heaps of \
             the textures a frame samples, and back to normal at its first live piece",
            if on { "on" } else { "off" },
            if levels { "" } else { ", which are off" }
        );
        on
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Pool(Option<Pool>),
    StreamedLive,
    StreamedCold,
    StreamedDrained,
    ColdCopy,
}

pub(crate) fn level_of(kind: Kind, tiers: bool) -> Level {
    match kind {
        Kind::Pool(Some(Pool::Textures | Pool::AliasPool | Pool::FrameGen | Pool::Sharpen | Pool::Diagnostics)) => {
            Level::Top
        }
        Kind::Pool(Some(Pool::Streamed)) | Kind::StreamedLive => Level::Normal,
        Kind::StreamedCold if tiers => Level::Low,
        Kind::StreamedCold => Level::Normal,
        Kind::StreamedDrained => Level::Low,
        Kind::ColdCopy => Level::Minimum,
        Kind::Pool(
            None
            | Some(
                Pool::Copies
                | Pool::FedHeap
                | Pool::Geometry
                | Pool::RayTracing
                | Pool::Bind
                | Pool::Upload
                | Pool::ReadBack,
            ),
        ) => Level::Middle,
    }
}
