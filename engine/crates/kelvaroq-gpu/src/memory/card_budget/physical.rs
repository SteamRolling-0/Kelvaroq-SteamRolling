// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::rules;

pub(crate) const MARGIN_MOST: u64 = 1024 << 20;
pub(crate) const OTHERS_WINDOW: Duration = Duration::from_secs(10);

pub(crate) fn default_margin(total: u64) -> u64 {
    MARGIN_MOST.min(total / 15)
}

pub(crate) fn margin_of(value: Option<&str>, total: u64) -> Option<u64> {
    match value.map(str::trim) {
        Some("0") => None,
        Some(v) => Some(
            v.parse::<u64>()
                .ok()
                .filter(|&mb| mb > 0)
                .map_or_else(|| default_margin(total), |mb| mb << 20),
        ),
        None => Some(default_margin(total)),
    }
}

pub(crate) fn same_card(nvml_total: u64, dedicated: u64) -> bool {
    dedicated > 0 && nvml_total.abs_diff(dedicated) <= nvml_total.max(dedicated) / 8
}

pub(crate) fn target(total: u64, others: u64, ballast: u64, margin: u64) -> u64 {
    total
        .saturating_sub(others)
        .saturating_sub(ballast)
        .saturating_sub(margin)
}

pub(crate) fn others(nvml_used: u64, ours: u64) -> u64 {
    nvml_used.saturating_sub(ours)
}

pub(crate) fn budget_for(target: u64) -> u64 {
    let small = target < rules::target(rules::SMALL_UNDER);
    let floor = rules::margin_floor(if small { 0 } else { rules::SMALL_UNDER });
    let mut budget = target.saturating_add(target.div_ceil(15).max(floor));
    if small {
        budget = budget.min(rules::SMALL_UNDER - 1);
    }
    for _ in 0..3 {
        if budget > 0 && rules::target(budget - 1) >= target && target > 0 {
            budget -= 1;
        }
    }
    budget
}

pub(crate) fn tense(used: u64, target: u64, margin: u64, was: bool) -> bool {
    if was {
        used.saturating_add(margin / 2) > target
    } else {
        used > target
    }
}

pub(crate) fn bound_of(budget: u64, own: u64, target: u64, tense: bool) -> u64 {
    if tense {
        budget.min(budget_for(target).max(own / 2))
    } else {
        budget
    }
}

#[derive(Default)]
pub(crate) struct Others {
    samples: VecDeque<(Duration, u64)>,
}

impl Others {
    pub(crate) fn push(&mut self, at: Duration, others: u64) -> u64 {
        while self
            .samples
            .front()
            .is_some_and(|s| at.saturating_sub(s.0) >= OTHERS_WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((at, others));
        self.samples.iter().map(|s| s.1).max().unwrap_or(others)
    }
}

fn dxgi_bound(budget: u64, own: u64, system: u64, margin: u64) -> u64 {
    if margin == 0 {
        return budget;
    }
    bound_of(budget, own, system.saturating_sub(margin), true)
}

fn dxgi_margin(
    compat: bool,
    vendor: u32,
    dedicated: u64,
    nvml: bool,
    setting: Option<&str>,
) -> u64 {
    if compat
        && vendor == crate::platform::compat::NVIDIA
        && !nvml
        && (1..=8 << 30).contains(&dedicated)
    {
        margin_of(setting, dedicated).unwrap_or(0)
    } else {
        0
    }
}

static DXGI_MARGIN: AtomicU64 = AtomicU64::new(0);

static TARGET: AtomicU64 = AtomicU64::new(0);
static TENSE: AtomicBool = AtomicBool::new(false);
static SEEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static TENSES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn margin() -> Option<u64> {
    static MARGIN: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    if let Some(&margin) = MARGIN.get() {
        return margin;
    }
    let asked = std::env::var("KELVAROQ_CARD_PHYSICAL_ROOM").ok();
    let dedicated = crate::host::dedicated_memory();
    if dedicated == 0 && asked.as_deref().map(str::trim) != Some("0") {
        return None;
    }
    *MARGIN.get_or_init(|| {
        let card = crate::memory::ballast::card_memory();
        let compat = crate::platform::compat::active();
        let vendor = if compat && dedicated > 0 { crate::host::vendor() } else { 0 };
        let bytes = dxgi_margin(compat, vendor, dedicated, card.is_some(), asked.as_deref());
        if bytes > 0 {
            DXGI_MARGIN.store(bytes, Relaxed);
            tracing::info!(
                margin_mb = bytes >> 20,
                "Host compatibility: NVML unavailable, reserving room below the DXGI budget"
            );
            return None;
        }
        let emulated = crate::memory::ballast::emulated();
        let margin = card.and_then(|(total, _)| {
            let size = if emulated > 0 { total.min(emulated) } else { total };
            margin_of(asked.as_deref(), size).filter(|_| same_card(total, dedicated))
        });
        let why = match (asked.as_deref().map(str::trim), card) {
            (Some("0"), _) => "off (=0)".to_owned(),
            (_, None) => "off: no NVML on this card".to_owned(),
            (_, Some((total, _))) if !same_card(total, dedicated) => format!(
                "off: NVML's first card ({} MB) is not the host's ({} MB)",
                total >> 20,
                dedicated >> 20
            ),
            _ => format!("on, {} MB left free on the card", margin.unwrap_or(0) >> 20),
        };
        tracing::info!(
            "card memory: the physical room {why} (KELVAROQ_CARD_PHYSICAL_ROOM: a margin in MB, 0 off; unset 1024 MB, or \
             a fifteenth of a smaller card): past the card's memory less the other programs' (NVML, {} s window) \
             less the margin, the layer's budget follows that target until the use is half the margin under it",
            window_seconds()
        );
        margin
    })
}

fn window_seconds() -> u64 {
    if *super::hysteresis::ENABLED { 1 } else { OTHERS_WINDOW.as_secs() }
}

pub(crate) fn second() {
    static STATE: Mutex<Option<(Instant, Others)>> = Mutex::new(None);
    let Some(margin) = margin() else { return };
    let Some((total, nvml_used)) = crate::memory::ballast::card_memory() else {
        return;
    };
    let Some([_, ours, ..]) = crate::host::host().and_then(|h| h.video_memory()) else {
        return;
    };
    let ballast = crate::memory::ballast::bytes();
    let held = {
        let mut state = STATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (start, others_window) =
            state.get_or_insert_with(|| (Instant::now(), Others::default()));
        let current = others(nvml_used, ours);
        if *super::hysteresis::ENABLED {
            current
        } else {
            others_window.push(start.elapsed(), current)
        }
    };
    let target = target(total, held, ballast, margin);
    let used = ours.saturating_sub(ballast);
    let was = TENSE.load(Relaxed);
    let now = tense(used, target, margin, was);
    TARGET.store(target, Relaxed);
    TENSE.store(now, Relaxed);
    for (i, v) in [margin, held, nvml_used, total].into_iter().enumerate() {
        SEEN[i].store(v, Relaxed);
    }
    if now {
        TENSES[1].fetch_add(1, Relaxed);
    }
    if now != was {
        if now {
            TENSES[0].fetch_add(1, Relaxed);
        }
        let mb = |b: u64| b >> 20;
        tracing::info!(
            "card memory: physically {}: NVML {} of {} MB for every program, the others {} MB (their highest of {} s), \
             this process {} MB; the physical target {} MB ({} MB left free); the layer's budget {} (KELVAROQ_CARD_PHYSICAL_ROOM)",
            if now { "tense" } else { "with room again" },
            mb(nvml_used),
            mb(total),
            mb(held),
            window_seconds(),
            mb(used),
            mb(target),
            mb(margin),
            if now {
                format!(
                    "held at {} MB until the use is {} MB under the target",
                    mb(budget_for(target)),
                    mb(margin / 2)
                )
            } else {
                "the system's again".to_owned()
            }
        );
    }
}

pub(crate) fn bound(budget: u64, own: u64, system: u64) -> u64 {
    let target = TARGET.load(Relaxed);
    if target == 0 {
        return dxgi_bound(budget, own, system, DXGI_MARGIN.load(Relaxed));
    }
    bound_of(budget, own, target, TENSE.load(Relaxed))
}

pub(super) fn others_mb() -> Option<u64> {
    (SEEN[3].load(Relaxed) != 0).then(|| SEEN[1].load(Relaxed) >> 20)
}

pub(crate) fn is_tense() -> bool {
    TENSE.load(Relaxed)
}

pub(crate) fn room_for(used: u64, grown: u64, bytes: u64) -> bool {
    let target = TARGET.load(Relaxed);
    target == 0 || used.saturating_add(grown).saturating_add(bytes) <= target
}

pub(crate) fn line() -> String {
    let dxgi = DXGI_MARGIN.load(Relaxed);
    if dxgi != 0 {
        return format!(
            "; Host compatibility: {} MB reserved below DXGI budget (no NVML)",
            dxgi >> 20
        );
    }
    let target = TARGET.load(Relaxed);
    if target == 0 {
        return "; the physical room (KELVAROQ_CARD_PHYSICAL_ROOM) not in effect".to_owned();
    }
    let [margin, others, nvml_used, total] = std::array::from_fn(|i| SEEN[i].load(Relaxed) >> 20);
    format!(
        "; the physical room (KELVAROQ_CARD_PHYSICAL_ROOM) {margin} MB: NVML {nvml_used} of {total} MB, the others {others} \
         MB, the physical target {} MB, {}; tense {} times since the start, {} s in all",
        target >> 20,
        if TENSE.load(Relaxed) {
            "tense"
        } else {
            "with room"
        },
        TENSES[0].load(Relaxed),
        TENSES[1].load(Relaxed)
    )
}
