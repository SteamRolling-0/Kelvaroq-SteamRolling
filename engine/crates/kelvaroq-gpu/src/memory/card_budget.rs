// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::memory::host_pools::Pool;

mod cap_source;
pub(crate) use cap_source::Source;
mod drain;
mod gate;
mod grain;
pub(crate) mod hysteresis;
mod levels;
pub mod limits;
pub(crate) mod physical;
pub(crate) mod pressure;
mod rules;
pub mod small_profile;
pub(crate) mod trim;

use drain::whole_heaps_on;
pub(crate) use drain::{drain, draining};
use gate::cap_rule;
pub(crate) use gate::{
    Hold, cap_may_hold, ceiling_hold, ceiling_room, gate_hold, gate_on, gate_route, gate_take, held_at_gate, past_cap,
    past_cap_bytes, past_target, real_size_on, required_heap, say_report, ungrow, whole_heaps,
};
use grain::GRAIN_ON;
pub(crate) use grain::{GRAIN_BLOCKS, small_grain, waste_bound};
#[cfg(test)]
pub(crate) use grain::grain_unset_on_budget;
use levels::{LEVELS_ON, TIERS_ON};
pub(crate) use levels::{Kind, Level, level_of, levels_on, tiers_on};
pub(crate) use rules::{
    CAP_UNDER, EVACUATE_BYTES, GATE_SMALL_HEAP, Grow, SPARSE_PCT, cold_heap, evacuate_first, evacuate_fits,
    evacuate_limits, heap_room, sparse,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    Cache = 0,
    Placeable,
    TitleDemand,
    Required,
}

pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

static ASKED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn requested() -> u64 {
    ASKED.load(Relaxed)
}

static FIXED:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
pub fn budget_fixed()->bool {FIXED.load(Relaxed)}

pub fn ask(budget: Option<u64>) {
    FIXED.store(budget.is_some(),Relaxed);
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB; the lower of it and the system's holds", b >> 20);
    }
}

pub fn set_file_limit(mb: u64) {
    let cli = ASKED.load(Relaxed);
    if cli == 0 {
        ASKED.store(mb << 20, Relaxed);
    } else if (cli >> 20) != mb {
        tracing::warn!("graphics: vram_limit_mb={mb} not applied: overridden by --card-budget");
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    pub(crate) budget: u64,
    pub(crate) system: u64,
    pub(crate) used: u64,
    pub(crate) shared: u64,
}

impl Figures {
    pub(crate) fn target(&self) -> u64 {
        limits::target(self.budget)
    }

    pub(crate) fn reserve(&self) -> u64 {
        rules::reserve(self.budget)
    }

    pub(crate) fn kept_asked(&self) -> u64 {
        rules::kept_asked(self.used, self.reserve(), self.target())
    }

    pub(crate) fn pressed(&self, was: bool) -> bool {
        rules::pressed(self.used, self.target(), self.reserve(), was)
    }

    pub(crate) fn ceiling(&self) -> u64 {
        rules::ceiling(self.budget)
    }

    pub(crate) fn hold_recent(&self) -> bool {
        rules::hold_recent(self.used, self.budget, 0)
    }

    pub(crate) fn shown(&self) -> (u64, u64) {
        (self.used, self.budget)
    }
}

const HELD: Duration = Duration::from_millis(50);

struct Look {
    frame: u64,
    at: Option<Instant>,
    figures: Option<(Figures, Source)>,
    heaps: u64,
    admission: u64,
    history: hysteresis::History,
}

impl Look {
    fn read(&self, growth: bool) -> (Option<Figures>, u64) {
        let figures = self.figures.map(|(f, _)| {
            if growth { Figures { budget: self.admission, ..f } } else { f }
        });
        (figures, self.heaps)
    }
}

static LOOK: std::sync::LazyLock<Mutex<Look>> = std::sync::LazyLock::new(|| Mutex::new(Look {
    frame: 0, at: None, figures: None, heaps: 0, admission: 0, history: Default::default(),
}));
static ADJUSTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn adjusting() -> bool {
    ADJUSTING.load(Relaxed)
}

pub(crate) fn last_figures() -> Option<Figures> {
    LOOK.try_lock().ok()?.figures.map(|(f, _)| f)
}

fn look(growth: bool) -> (Option<Figures>, u64) {
    current_look().read(growth)
}

fn current_look() -> std::sync::MutexGuard<'static, Look> {
    let frame = crate::submission::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return l;
    }
    let asked = ASKED.load(Relaxed);
    let ballast = crate::memory::ballast::bytes();
    let groups = crate::host::host().and_then(|h| h.video_memory());
    let now = hysteresis::sample_time(*hysteresis::ENABLED, *hysteresis::PULSE, Instant::now);
    let sampled = groups.map(|groups @ [system, used, _, shared]| {
        let emulated = crate::memory::ballast::emulated();
        let system = now.map_or(system, |at| l.history.input(at, system));
        let [budget, system, used] = rules::figures(system, used, ballast, emulated, asked);
        let asked_stage = budget;
        let own = budget;
        let mut budget = budget.saturating_sub(crate::memory::commit::margin::card_cut()).max(own / 2);
        if let Some(cap) = crate::memory::commit::margin::card_cap_mb(own >> 20, used >> 20) {
            budget = budget.min(cap << 20).max(own / 2);
        }
        let margined = budget;
        let raw = physical::bound(budget, own, system);
        let source = cap_source::source_of(system, asked_stage, margined, raw);
        l.admission = raw;
        let budget = if let Some(at) = now
            && *hysteresis::ENABLED
        {
            let hard = [asked, emulated]
                .into_iter()
                .filter(|&v| v > 0)
                .min()
                .unwrap_or(u64::MAX);
            let emergency = crate::memory::commit::margin::arena_emergency_for(0);
            l.history.observe_local(
                at,
                raw,
                hard,
                [groups[0], groups[1]],
                emergency,
                *hysteresis::DXGI_GUARD,
            )
        } else {
            raw
        };
        let f = Figures { budget, system, used, shared };
        cap_source::say(source, raw);
        if now.is_some() {
            l.history.record(source, groups, raw, f);
        }
        (f, source)
    });
    if sampled.is_none()
        && now.is_some_and(|at| *hysteresis::ENABLED && l.history.interrupted(at))
    {
        l.admission = 0;
    } else {
        l.figures = sampled;
    }
    if now.is_some() {
        ADJUSTING.store(
            l.figures.is_some_and(|(f, _)| f.budget > l.admission),
            Relaxed,
        );
    }
    l.heaps = crate::textures::heap::bytes().map_or(0, |[heaps, _]| heaps);
    PLACED_SINCE.store(0, Relaxed);
    CAP_SINCE.store(0, Relaxed);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|(f, _)| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    l
}

pub(crate) fn panel_figures() -> Option<(Figures, Source)> {
    current_look().figures
}

pub(crate) fn last_budget() -> Option<(u64, Source)> {
    LOOK.try_lock()
        .ok()?
        .figures
        .map(|(f, source)| (f.budget, source))
}

pub(crate) fn figures() -> Option<Figures> {
    look(false).0
}

pub(crate) fn figures_now() -> Option<Figures> {
    LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).at = None;
    look(false).0
}

static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn ask_texture_detail(levels: Option<u32>) {
    small_profile::player_chose(levels == Some(0));
    ask_texture_drop(levels.unwrap_or(0));
}

pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

const MOST_TEXTURE_DROP: u32 = 2;

pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

pub fn texture_drop_at(band: u32) -> u32 {
    texture_drop().max(small_profile::band_drop(small_profile::step(), band)).min(MOST_TEXTURE_DROP)
}

pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        "not in effect: the title's band choice is not the layer's on this build".to_owned()
    }
}

pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look(true) else { return true };
    let grown = crate::textures::heap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    rules::may_grow(f.used, grown, bytes, f.target())
}

pub(crate) fn ahead_hold(bytes: u64) -> Option<Hold> {
    let (f, at_look) = look(true);
    if let Some(f) = f {
        let grown = crate::textures::heap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
        if !physical::room_for(f.used, grown, bytes) {
            return None;
        }
    }
    if gate_on() { gate_hold(bytes) } else { may_grow(bytes).then(Hold::none) }
}

pub(crate) fn ahead_pressed() -> bool {
    let tense = physical::is_tense() || crate::memory::commit::margin::pressed();
    if !*hysteresis::ENABLED {
        return tense || figures().is_some_and(|f| f.used > f.target());
    }
    figures().is_some_and(|f| f.used > f.target()) || (tense && !adjusting())
}

pub(crate) fn may_place(bytes: u64) -> bool {
    let Some(f) = look(true).0 else { return true };
    let margin = pressure::margin(f.budget);
    rules::claim(&PLACED_SINCE, bytes, |placed| rules::may_place(f.used, placed, bytes, f.budget, margin))
}

pub(crate) fn room_short(bytes: u64) -> bool {
    figures().is_some_and(|f| {
        !rules::may_place(f.used, PLACED_SINCE.load(Relaxed), bytes, f.budget, pressure::margin(f.budget))
    })
}

static SHARE_BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub(crate) fn log_sizing() {
    use std::sync::atomic::Ordering::Relaxed as R;
    crate::textures::mips::grace::report();
    let f = figures();
    let budget = f.map_or(0, |f| f.budget);
    tracing::info!(
        "pool sizing: budget {} MB ({} 12288 MB); alias pool {}; kept mip textures {} MB, the cache {}; drops held back for \
         a texture let go less than 10 s ago {}",
        budget >> 20,
        if budget < SIZED_SHARE_UNDER { "sized: under" } else { "not sized: at or over" },
        match share_forced().or_else(|| SHARE_BY_BUDGET.get().copied()) {
            Some(true) => "shared",
            Some(false) => "not shared",
            None => "not laid out yet",
        },
        crate::textures::mips::kept_bytes() >> 20,
        if crate::textures::mips::SIZING_PRESSED.load(R) { "giving way to pressure (the use past the target)" } else { "kept" },
        crate::textures::mips::SIZING_HELD_BACK.load(R),
    );
    static SAID: AtomicU64 = AtomicU64::new(0);
    let recent = crate::textures::mips::SIZING_RECENT_DROPPED.load(R);
    if SAID.swap(recent, R) != recent {
        tracing::info!(
            "pool sizing: kept mip textures let go less than 10 s ago dropped all the same, the card's use past its budget \
             less {} MB (now {} MB): {} since the start",
            pressure::margin(budget) >> 20,
            budget >> 20,
            recent
        );
    }
}

pub(crate) const SIZED_SHARE_UNDER: u64 = 12 << 30;

pub(crate) fn share_pool() -> bool {
    share_forced().unwrap_or_else(|| match SHARE_BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| {
            *SHARE_BY_BUDGET.get_or_init(|| {
                let under = share_line();
                let share = shares_by_budget(f.budget);
                if share {
                    tracing::info!(
                        budget_mb = f.budget >> 20,
                        under_mb = under >> 20,
                        "alias pool: its host copies share memory as the title's resources share pages (budget under the line)"
                    );
                }
                share
            })
        }),
    })
}

static SHARE_SETTING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_share_setting(share: Option<bool>) {
    SHARE_SETTING.store(
        match share {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        Relaxed,
    );
}

pub(crate) fn share_setting() -> Option<bool> {
    match SHARE_SETTING.load(Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

pub(crate) fn share_forced() -> Option<bool> {
    share_asked().or_else(share_setting)
}

pub(crate) fn share_asked() -> Option<bool> {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("KELVAROQ_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    *ASKED
}

pub(crate) fn share_line() -> u64 {
    SHARE_UNDER
}

fn shares_by_budget(budget: u64) -> bool {
    budget < share_line()
}

const SHARE_UNDER: u64 = 10 << 30;

static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

static CAP_SINCE: AtomicU64 = AtomicU64::new(0);

pub(crate) const LOOKS: usize = 0;
pub(crate) const LOOKS_OVER: usize = 1;
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
pub(crate) const PAST_CAP: usize = 9;
pub(crate) const CAP_CARD_HEAPS: usize = 10;
pub(crate) const CAP_PC_HEAPS: usize = 11;
pub(crate) const CAP_TEXTURES_PC: usize = 12;
pub(crate) const CAP_WHOLE_HEAPS: usize = 13;
pub(crate) const CAP_WHOLE_BYTES: usize = 14;
pub(crate) const GATE_SMALL_HEAPS: usize = 15;
pub(crate) const GATE_CEILING_HEAPS: usize = 16;
pub(crate) const PC_NOT_KEPT: usize = 17;
pub(crate) const DRAIN_LOOKS: usize = 18;
pub(crate) const DRAIN_DROPPED: usize = 19;
pub(crate) const DRAIN_DROPPED_BYTES: usize = 20;
pub(crate) const GRAIN_REFUSED: usize = 21;
pub(crate) const GRAIN_OWN: usize = 22;
pub(crate) const LEVEL_TOP: usize = 23;
pub(crate) const LEVEL_MIDDLE: usize = 24;
pub(crate) const LEVEL_DRAINED: usize = 25;
pub(crate) const LEVEL_BACK: usize = 26;
pub(crate) const GATE_CEILING_REFUSED: usize = 27;
pub(crate) const COUNTS: usize = 28;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static TOTAL: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
    TOTAL[what].fetch_add(n, Relaxed);
}

pub(crate) fn totals() -> [u64; COUNTS] {
    std::array::from_fn(|i| TOTAL[i].load(Relaxed))
}

pub(crate) fn line(a: &crate::memory::host_pools::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::memory::host_pools::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::memory::host_pools::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let tiers = crate::textures::heap::tiers_counts();
    let heaps = crate::textures::heap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::textures::heap::block()),
            mb(all.saturating_sub(pooled))
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB; the growth gate {} (KELVAROQ_CARD_GATE), its line the target, the \
         use {} MB past it, its ceiling {} MB; since the last line: {} heaps held at the gate, {} heaps made past target \
         (the required), {} heaps of placed buffers of 32 MB, {} heaps of geometry's tiles in the PC's memory, {} \
         streamed textures in the PC's memory, {} streamed heaps emptied whole ({} MB of kept textures), {} streamed \
         heaps made under the ceiling, {} streamed textures of the PC's memory let go and not kept; whole heaps \
         (KELVAROQ_CARD_WHOLE_HEAPS) {}: {} looks draining, {} kept textures dropped from the drained heaps ({} MB); the \
         small grain (KELVAROQ_CARD_SMALL_GRAIN) {}: {} heaps refused by the waste bound, {} textures given a heap of \
         their own for it; the residency levels (KELVAROQ_CARD_RESIDENCY_LEVELS) {}: {} objects at the top, {} at the \
         middle, {} streamed heaps lowered as drained, {} raised back; the residency tiers (KELVAROQ_RESIDENCY_TIERS) {}: \
         {} streamed heaps of kept textures alone lowered since the start, {} raised back, {} low now{}{}",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system && *hysteresis::ENABLED {
            " (capped)"
        } else if f.budget < f.system {
            " (--card-budget)"
        } else {
            ""
        },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
        if rules::cap_on(cap_rule(), f.budget) { "on" } else { "off" },
        mb(past_cap_bytes(&f)),
        mb(rules::ceiling(f.budget)),
        c[PAST_CAP],
        c[CAP_CARD_HEAPS],
        c[GATE_SMALL_HEAPS],
        c[CAP_PC_HEAPS],
        c[CAP_TEXTURES_PC],
        c[CAP_WHOLE_HEAPS],
        mb(c[CAP_WHOLE_BYTES]),
        c[GATE_CEILING_HEAPS],
        c[PC_NOT_KEPT],
        if whole_heaps_on() { "on" } else { "off" },
        c[DRAIN_LOOKS],
        c[DRAIN_DROPPED],
        mb(c[DRAIN_DROPPED_BYTES]),
        if GRAIN_ON.get() == Some(&true) { "on" } else { "off" },
        c[GRAIN_REFUSED],
        c[GRAIN_OWN],
        if LEVELS_ON.get() == Some(&true) { "on" } else { "off" },
        c[LEVEL_TOP],
        c[LEVEL_MIDDLE],
        c[LEVEL_DRAINED],
        c[LEVEL_BACK],
        if TIERS_ON.get() == Some(&true) { "on" } else { "off" },
        tiers[0],
        tiers[1],
        tiers[2],
        physical::line(),
        crate::textures::heap::ahead_line(),
    )
}
