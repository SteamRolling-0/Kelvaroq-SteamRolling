// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod series;
pub(super) mod steps;

pub(crate) use steps::{CALM, GIVE, LOWER};

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, OnceLock};

static LEVEL: AtomicU8 = AtomicU8::new(CALM);
static COMMIT_ON: AtomicBool = AtomicBool::new(false);
static OVER_ON: AtomicBool = AtomicBool::new(false);
static WARN: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];

pub(crate) static WARN_BY_SOURCE: LazyLock<bool> = LazyLock::new(|| {
    warn_by_source(
        std::env::var("KELVAROQ_VRAM_WARN_BY_SOURCE")
            .ok()
            .as_deref(),
    )
});

fn warn_by_source(setting: Option<&str>) -> bool {
    setting.map(str::trim) != Some("0")
}

static VRAM_SHORT: AtomicBool = AtomicBool::new(false);
static BUDGET_EVENTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static CACHE_BYTES: AtomicU64 = AtomicU64::new(0);
static SPILL: AtomicU64 = AtomicU64::new(0);
static MINUTE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn spill_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = steps::spill::on_by(std::env::var("KELVAROQ_VRAM_SPILL").ok().as_deref());
        tracing::info!(
            on,
            least_mb = steps::spill::LEAST >> 20,
            "card memory: {} (KELVAROQ_VRAM_SPILL)",
            if on {
                "the PC's memory for the card the layer did not place there, grown since the card \
                 last had room, counts in the card's use: the rule over the budget sees a card the \
                 system already spills"
            } else {
                "the card's own use alone, as before"
            }
        );
        on
    })
}

pub(crate) fn spill() -> u64 {
    SPILL.load(Relaxed)
}

pub(crate) fn take_minute() -> [u64; 2] {
    [MINUTE[0].swap(0, Relaxed), MINUTE[1].swap(0, Relaxed)]
}

fn placed_in_pc() -> [u64; 2] {
    [
        crate::memory::host_pools::now().total(crate::memory::host_pools::Place::Pc),
        crate::memory::hybrid::direct_reads::in_place_bytes(),
    ]
}

static GATE_ASK: AtomicU64 = AtomicU64::new(0);

pub(crate) fn ask(bytes: u64) {
    if !super::adjusting() {
        crate::textures::mips::want_whole_heaps(bytes);
        GATE_ASK.fetch_max(bytes, Relaxed);
    }
}

pub(crate) fn take_ask() -> u64 {
    GATE_ASK.swap(0, Relaxed)
}

pub(crate) fn cache_bytes() -> u64 {
    CACHE_BYTES.load(Relaxed)
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_VRAM_FULL").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            threshold_pct = pct(),
            commit_pct = commit_pct(),
            "card nearly full: {} (KELVAROQ_VRAM_FULL)",
            if on {
                "the layer reacts at the threshold on every card: cold memory under the streamed textures, the kept mip \
                 textures given way, then the cold copies given back; at once over the budget, down to the budget less \
                 its margin, under which the caches and the copies it may do without stay; the same near the commit limit"
            } else {
                "followed and warned of, no reaction, no ceiling"
            }
        );
        on
    })
}

pub(crate) fn margin(budget: u64) -> u64 {
    if on() { super::rules::margin(budget) } else { 0 }
}

pub(crate) fn over() -> bool {
    OVER_ON.load(Relaxed)
}

fn share(name: &str, default: u64, range: std::ops::RangeInclusive<u64>) -> u64 {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|v| range.contains(v)).unwrap_or(default)
}

pub(crate) fn pct() -> u64 {
    static PCT: OnceLock<u64> = OnceLock::new();
    *PCT.get_or_init(|| share("KELVAROQ_VRAM_FULL_PCT", 92, 70..=99))
}

fn commit_pct() -> u64 {
    static PCT: OnceLock<u64> = OnceLock::new();
    *PCT.get_or_init(|| share("KELVAROQ_COMMIT_FULL_PCT", 90, 50..=99))
}

fn commit_reserve(ram: u64) -> u64 {
    static ASKED: OnceLock<Option<u64>> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let asked = std::env::var("KELVAROQ_COMMIT_RESERVE_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|mb| (512..=16384).contains(mb))
            .map(|mb| mb << 20);
        tracing::info!(
            ram_mb = ram >> 20,
            reserve_mb = steps::least_free(ram, asked) >> 20,
            "commit: the commit kept free under the system's limit before the layer's caches and copies give way: {} \
             (KELVAROQ_COMMIT_RESERVE_MB=<512..16384>; 2048 the rule before)",
            match asked {
                Some(_) => "the launch's",
                None if ram > 0 && ram < steps::SMALL_RAM => "3 GB, a PC of less than 24 GB of RAM",
                None => "2 GB",
            }
        );
        asked
    });
    steps::least_free(ram, asked)
}

pub(crate) fn level() -> u8 {
    LEVEL.load(Relaxed)
}

pub(crate) fn giving() -> bool {
    level() >= GIVE || COMMIT_ON.load(Relaxed)
}

pub(crate) fn shedding() -> bool {
    level() >= LOWER || COMMIT_ON.load(Relaxed)
}

pub(crate) fn commit_near() -> bool {
    COMMIT_ON.load(Relaxed)
}

pub(crate) fn give_goal(f: &super::Figures) -> u64 {
    let kept = crate::textures::mips::kept_bytes();
    let demand = f.used.saturating_sub(kept);
    let mut goal = steps::give_goal(demand, f.budget, pct());
    if COMMIT_ON.load(Relaxed) {
        goal = goal.max(super::rules::reserve(f.budget));
    }
    if OVER_ON.load(Relaxed) {
        goal = goal.max(steps::over_goal(&use_of(f, kept), super::rules::margin(f.budget)));
    }
    goal
}

fn use_of(f: &super::Figures, kept: u64) -> steps::Use {
    use_with(f, kept, moved_lately(f), spill())
}

fn use_with(f: &super::Figures, kept: u64, moved: u64, spilled: u64) -> steps::Use {
    steps::Use {
        used: f.used.saturating_add(spilled),
        kept,
        budget: f.budget,
        moved,
    }
}

static RECOVER: AtomicU64 = AtomicU64::new(0);
static CALM_MOVED: AtomicU64 = AtomicU64::new(u64::MAX);
static CALM_SHARED: AtomicU64 = AtomicU64::new(u64::MAX);
const RECOVER_LEAST: u64 = 64 << 20;

static ROOM_UNTIL: AtomicU64 = AtomicU64::new(0);

fn room_clock() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 + 1
}

pub(crate) fn make_room(for_: std::time::Duration) {
    ROOM_UNTIL.store(room_clock() + for_.as_micros() as u64, Relaxed);
}

pub(crate) fn making_room() -> bool {
    let until = ROOM_UNTIL.load(Relaxed);
    until != 0 && room_clock() < until
}

pub(crate) fn recover_bytes() -> u64 {
    RECOVER.load(Relaxed)
}

static MOVED_LOW: AtomicU64 = AtomicU64::new(u64::MAX);
static SHARED_LOW: AtomicU64 = AtomicU64::new(u64::MAX);

const SHARED_LEAST: u64 = 128 << 20;

fn moved_lately(f: &super::Figures) -> u64 {
    let now = crate::memory::resident::moved_out();
    let nvml = now.saturating_sub(MOVED_LOW.load(Relaxed).min(now));
    let shared = f.shared.saturating_sub(SHARED_LOW.load(Relaxed).min(f.shared));
    nvml.max(if shared >= SHARED_LEAST { shared } else { 0 })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warning {
    OverBudget,
    CardFull,
    CommitFull,
}

pub(crate) fn warning() -> Option<Warning> {
    if WARN[2].load(Relaxed) {
        Some(Warning::OverBudget)
    } else if WARN[0].load(Relaxed) {
        Some(Warning::CardFull)
    } else if WARN[1].load(Relaxed) {
        Some(Warning::CommitFull)
    } else {
        None
    }
}

pub(crate) fn session_pressure(f: &super::Figures) -> bool {
    let u = use_of(f, cache_bytes());
    let warned = warning();
    steps::over(&u)
        || (spill_on() && warned == Some(Warning::OverBudget))
        || (warned == Some(Warning::CardFull) && steps::full(&u, pct()))
}

pub(crate) fn vram_short() -> bool {
    VRAM_SHORT.load(Relaxed)
}

fn vram_short_at(u: &steps::Use, previous_moved: Option<u64>) -> bool {
    u.budget > 0
        && (u.used > u.budget
            || previous_moved.is_some_and(|last| u.moved.saturating_sub(last) >= steps::MOVED_FULL))
}

fn memory() -> Option<steps::Memory> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 || m.ullTotalPageFile == 0 {
        return None;
    }
    Some(steps::Memory {
        total: m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile),
        limit: m.ullTotalPageFile,
        ram: m.ullTotalPhys,
        avail: m.ullAvailPhys,
    })
}

fn private() -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb) } != 0 {
        c.PrivateUsage as u64
    } else {
        0
    }
}

const LOWER_MOST: usize = 512;

struct Watch {
    card: steps::Card,
    budget: u64,
    low_margin: super::hysteresis::LowMargin,
    commit: steps::Commit,
    began: Option<std::time::Instant>,
    used_at_start: u64,
    lowest: u64,
    lowered: [u64; 2],
    totals_at_start: [u64; 3],
    trimmed: u64,
    since_trim: u32,
    since_line: u32,
    moved: std::collections::VecDeque<(u64, u64)>,
    previous_moved: Option<u64>,
    spill: steps::spill::Spill,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    card: steps::Card::new(),
    budget: 0,
    low_margin: super::hysteresis::LowMargin::new(),
    commit: steps::Commit::new(),
    began: None,
    used_at_start: 0,
    lowest: 0,
    lowered: [0; 2],
    totals_at_start: [0; 3],
    trimmed: 0,
    since_trim: u32::MAX,
    since_line: 0,
    moved: std::collections::VecDeque::new(),
    previous_moved: None,
    spill: steps::spill::Spill::new(),
});

fn totals() -> [u64; 3] {
    [
        crate::textures::resource::given_back()[1],
        crate::memory::shadow::given_back()[1],
        super::totals()[super::KEPT_DROPPED_BYTES],
    ]
}

pub(crate) fn second() {
    let Some(f) = super::figures() else {
        VRAM_SHORT.store(false, Relaxed);
        SPILL.store(0, Relaxed);
        WATCH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .previous_moved = None;
        return;
    };
    let placed = spill_on().then(placed_in_pc);
    {
        let mut w = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        w.moved.push_back((crate::memory::resident::moved_out(), f.shared));
        if w.moved.len() > 60 {
            w.moved.pop_front();
        }
        MOVED_LOW.store(w.moved.iter().map(|m| m.0).min().unwrap_or(0), Relaxed);
        SHARED_LOW.store(w.moved.iter().map(|m| m.1).min().unwrap_or(0), Relaxed);
        let spilled = placed.map_or(0, |[pools, in_place]| {
            let unexplained = steps::spill::unexplained(f.shared, pools, in_place);
            w.spill.second(unexplained, f.used, f.target(), f.ceiling())
        });
        SPILL.store(spilled, Relaxed);
        MINUTE[0].fetch_max(spilled, Relaxed);
    }
    let u = use_of(&f, crate::textures::mips::kept_bytes());
    if spill_on() && steps::over(&u) {
        MINUTE[1].fetch_add(1, Relaxed);
    }
    CACHE_BYTES.store(u.kept, Relaxed);
    recovery(&f);
    let memory = memory();
    series::row(&f, &u, memory.as_ref(), private);
    let on = on();
    let mut w = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let previous = w.previous_moved.replace(u.moved);
    VRAM_SHORT.store(vram_short_at(&u, previous), Relaxed);
    let (was, over_was) = (w.card.level, w.card.over);
    release_on_rise(&mut w, &u);
    let level = w.card.second(&u, pct(), super::rules::margin(f.budget));
    let commit_was = if *super::hysteresis::ENABLED {
        COMMIT_ON.load(Relaxed)
    } else {
        w.commit.on
    };
    let commit_on = memory.is_some_and(|m| {
        let least = commit_reserve(m.ram);
        let full = w.commit.second(&m, commit_pct(), least);
        if !*super::hysteresis::ENABLED {
            return full;
        }
        let low = steps::commit_full(&m, commit_pct(), least);
        let urgent = crate::memory::commit::margin::arena_emergency_for(0);
        w.low_margin.sustained(std::time::Instant::now(), low, urgent) && (full || urgent)
    });
    WARN[1].store(w.commit.warn(), Relaxed);
    COMMIT_ON.store(on && commit_on, Relaxed);
    publish(&w.card, on);
    let watching = level != CALM || commit_on;
    begin(&mut w, &f, watching);
    if on && level >= LOWER {
        lower(&mut w);
    }
    w.since_trim = w.since_trim.saturating_add(1);
    if on && commit_on && (!commit_was || w.since_trim >= 10) {
        w.trimmed += crate::memory::shadow::trim_pool();
        w.since_trim = 0;
    }
    w.since_line = w.since_line.saturating_add(1);
    let changed = level != was || w.card.over != over_was || commit_on != commit_was;
    if changed || w.since_line >= if watching { 5 } else { 30 } {
        w.since_line = 0;
        line(&w, &u, &f, memory, on);
    }
    if !watching {
        w.began = None;
    }
    drop(w);
    super::small_profile::second(&super::small_profile::Sample {
        used: u.used,
        target: f.target(),
        over: steps::over(&u),
        moved: moved_lately(&f),
        giving: on && level >= GIVE,
        commit: on && commit_on,
        busy_ms: crate::overlay::perf::card_time()[0],
    });
}

fn recovery(f: &super::Figures) {
    if !on() {
        RECOVER.store(0, Relaxed);
        return;
    }
    let moved = crate::memory::resident::moved_out();
    let over = f.used.saturating_sub(f.budget);
    let calm = LEVEL.load(Relaxed) == CALM && over == 0;
    if calm || CALM_MOVED.load(Relaxed) == u64::MAX {
        CALM_MOVED.store(moved, Relaxed);
        CALM_SHARED.store(f.shared, Relaxed);
    }
    let shared = f.shared.saturating_sub(CALM_SHARED.load(Relaxed));
    let out = moved.saturating_sub(CALM_MOVED.load(Relaxed)).max(if shared >= SHARED_LEAST { shared } else { 0 }) + over;
    RECOVER.store(if out >= RECOVER_LEAST { out } else { 0 }, Relaxed);
}

pub(crate) fn budget_moved() -> bool {
    BUDGET_EVENTS[0].fetch_add(1, Relaxed);
    let Some(f) = super::figures_now() else { return false };
    if !steps::over(&use_of(&f, 0)) {
        if *super::hysteresis::ENABLED {
            let u = use_of(&f, cache_bytes());
            let mut w = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if release_on_rise(&mut w, &u) {
                publish(&w.card, on());
            }
        }
        return false;
    }
    let u = use_of(&f, crate::textures::mips::kept_bytes());
    let mut w = WATCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    w.budget = f.budget;
    if !w.card.over_at_once(&u) {
        return false;
    }
    BUDGET_EVENTS[1].fetch_add(1, Relaxed);
    let on = on();
    publish(&w.card, on);
    begin(&mut w, &f, true);
    if on {
        lower(&mut w);
    }
    w.since_line = 0;
    line(&w, &u, &f, memory(), on);
    on
}

fn release_on_rise(w: &mut Watch, u: &steps::Use) -> bool {
    let last = std::mem::replace(&mut w.budget, u.budget);
    if *super::hysteresis::ENABLED && w.card.release_on_rise(last, u, pct()) {
        RECOVER.store(0, Relaxed);
        VRAM_SHORT.store(false, Relaxed);
        return true;
    }
    false
}

fn publish(card: &steps::Card, on: bool) {
    WARN[0].store(card.warn(), Relaxed);
    WARN[2].store(card.over, Relaxed);
    LEVEL.store(if on { card.level } else { CALM }, Relaxed);
    OVER_ON.store(on && card.over, Relaxed);
}

fn begin(w: &mut Watch, f: &super::Figures, watching: bool) {
    if watching && w.began.is_none() {
        w.began = Some(std::time::Instant::now());
        (w.used_at_start, w.lowest) = (f.used, f.used);
        w.lowered = [0; 2];
        w.totals_at_start = totals();
        w.trimmed = 0;
    }
    w.lowest = w.lowest.min(f.used);
}

fn lower(w: &mut Watch) {
    let [n, bytes] = crate::textures::resource::cold_priority_pass(LOWER_MOST);
    w.lowered[0] += n;
    w.lowered[1] += bytes;
}

fn line(w: &Watch, u: &steps::Use, f: &super::Figures, memory: Option<steps::Memory>, on: bool) {
    let mb = |b: u64| b >> 20;
    let now = totals();
    let since: [u64; 3] = std::array::from_fn(|i| now[i].saturating_sub(w.totals_at_start[i]));
    let step = if w.card.over {
        "over the budget: at once, the kept mip textures given way and the cold copies given back down to the budget less \
         its margin"
    } else {
        match w.card.level {
            CALM => "calm",
            LOWER => "nearly full: cold memory under the streamed textures, the kept mip textures given way",
            _ => "nearly full for a while: the cold copies given back too",
        }
    };
    let m = memory.unwrap_or(steps::Memory { total: 0, limit: 0, ram: 0, avail: 0 });
    let spilled = if spill_on() {
        let held = if w.spill.held() {
            "; the base held since the use reached the ceiling"
        } else {
            ""
        };
        format!(
            " ({} MB of it moved there by the system for want of room, counted in the use{held})",
            mb(spill())
        )
    } else {
        String::new()
    };
    tracing::info!(
        "card nearly full: step {} ({step}){}; cause: {}; the system's budget {} MB, the ceiling {} MB (the budget less \
         {} MB), the PC's shared memory for the card {} MB{spilled}; the system's word of a budget change {} times, {} of them \
         finding the card over it between two seconds; the use {} MB of a budget of {} MB ({} %), {} MB of it kept mip \
         textures (the demand {} %, the threshold {} %), about {} MB of the process moved out ({} MB in the last minute); \
         since the step began {} s ago: the use then {} MB, the lowest since {} MB ({} MB less); title textures' host \
         copies lowered under the streamed textures {} ({} MB), {} given the high priority back at a use since the \
         start; given back: title textures' host copies {} MB, title buffers' copies moved to the PC's memory {} \
         MB; kept mip textures dropped {} \
         MB; the commit {} of {} MB ({} %), the RAM {} MB with {} MB available, {} MB of commit kept free{}; this \
         process's private bytes {} MB; the room the cache holds back for the memory moved out to come back {} MB; the \
         panel warns: {} (KELVAROQ_VRAM_FULL)",
        w.card.level,
        if on { "" } else { ", no reaction: KELVAROQ_VRAM_FULL=0" },
        steps::cause(u, pct(), w.card.over),
        mb(f.system),
        mb(f.ceiling()),
        mb(super::rules::margin(f.budget)),
        mb(f.shared),
        BUDGET_EVENTS[0].load(Relaxed),
        BUDGET_EVENTS[1].load(Relaxed),
        mb(u.used),
        mb(u.budget),
        u.used.saturating_mul(100) / u.budget.max(1),
        mb(u.kept),
        u.demand().saturating_mul(100) / u.budget.max(1),
        pct(),
        mb(crate::memory::resident::moved_out()),
        mb(u.moved),
        w.began.map_or(0, |b| b.elapsed().as_secs()),
        mb(w.used_at_start),
        mb(w.lowest),
        mb(w.used_at_start.saturating_sub(w.lowest)),
        w.lowered[0],
        mb(w.lowered[1]),
        crate::textures::resource::cold_lowered()[2],
        mb(since[0]),
        mb(since[1]),
        mb(since[2]),
        mb(m.total),
        mb(m.limit),
        m.total.saturating_mul(100) / m.limit.max(1),
        mb(m.ram),
        mb(m.avail),
        mb(commit_reserve(m.ram)),
        if w.commit.on {
            format!(
                "; the commit near its limit or the RAM: the snapshot pool emptied ({} MB), the kept mip textures given way, \
                 the cold copies given back",
                mb(w.trimmed)
            )
        } else {
            String::new()
        },
        mb(private()),
        mb(recover_bytes()),
        match warning() {
            Some(Warning::OverBudget) => "the card's memory over its budget",
            Some(Warning::CardFull) if *WARN_BY_SOURCE => "the video memory budget nearly full",
            Some(Warning::CardFull) => "the card's memory full",
            Some(Warning::CommitFull) => "the commit near its limit or the RAM",
            None => "nothing",
        },
    );
}
