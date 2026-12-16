// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod rules;

use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, OnceLock};

use rules::Load;
pub(crate) use rules::{Candidate, Kind, Tier};

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_VRAM_TRIM").as_deref().map(str::trim) != Ok("0");
        tracing::info!(
            "vram trim: {} (KELVAROQ_VRAM_TRIM)",
            if on {
                "on: our copies and caches on the card the frames stopped using go back by age, the age shortening as \
                 the use nears the budget (calm 300 s, from 70 % 60 s, 80 % 20 s, 88 % 5 s, over the budget 2 s)"
            } else {
                "off"
            }
        );
        on
    })
}

pub(crate) struct Gone {
    pub(crate) objects: u64,
    pub(crate) bytes: u64,
    pub(crate) retired: Vec<Box<dyn Any>>,
}

impl Gone {
    pub(crate) fn none() -> Gone {
        Gone {
            objects: 0,
            bytes: 0,
            retired: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, bytes: u64, object: impl Any) {
        self.objects += 1;
        self.bytes += bytes;
        self.retired.push(Box::new(object));
    }
}

pub(crate) trait Sources {
    fn now(&self) -> u64;
    fn offer(&mut self, ms: u64, frames: u64, out: &mut Vec<Candidate>);
    fn let_go(&mut self, kind: Kind, chosen: &[Candidate]) -> Gone;
}

pub(crate) struct State {
    tier: Tier,
    ticks: u64,
    coalesce_calm: bool,
    stretch: u64,
    second: [u64; 2],
    window: VecDeque<[u64; 2]>,
    quiet_s: u64,
}

impl State {
    pub(super) fn new(coalesce_calm: Option<&str>) -> State {
        State {
            tier: Tier::Calm,
            ticks: 0,
            coalesce_calm: coalesce_calm.map(str::trim) == Some("1"),
            stretch: 1,
            second: [0; 2],
            window: VecDeque::new(),
            quiet_s: 0,
        }
    }

    pub(crate) fn stretch(&self) -> u64 {
        self.stretch
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tick {
    pub(crate) tier: Option<Tier>,
    pub(crate) was: Option<Tier>,
    pub(crate) passed: bool,
    coalesced: bool,
    pub(crate) gone: [[u64; 2]; 3],
    pub(crate) order: Vec<Candidate>,
}

pub(crate) fn step(
    state: &mut State,
    load: Option<Load>,
    sources: &mut impl Sources,
    at_once: bool,
    back: u64,
) -> Tick {
    state.ticks += 1;
    state.second[1] += back;
    if state.ticks.is_multiple_of(1000 / rules::TICK_MS) {
        state.window.push_back(state.second);
        if state.window.len() > rules::WINDOW_S {
            state.window.pop_front();
        }
        state.quiet_s = if state.second[1] > 0 {
            0
        } else {
            state.quiet_s + 1
        };
        let [let_go, back_soon] = state
            .window
            .iter()
            .fold([0, 0], |s, w| [s[0] + w[0], s[1] + w[1]]);
        state.stretch = rules::stretch(state.stretch, let_go, back_soon, state.quiet_s);
        state.second = [0; 2];
    }
    let was = state.tier;
    let tier = load.map_or(Tier::Calm, |l| rules::tier(&l, was));
    state.tier = tier;
    let mut out = Tick {
        tier: Some(tier),
        was: Some(was),
        ..Tick::default()
    };
    let Some(load) = load else { return out };
    let regular = state.ticks.is_multiple_of(u64::from(tier.pass().every));
    out.coalesced = state.coalesce_calm
        && at_once
        && !regular
        && was == Tier::Calm
        && tier == Tier::Calm
        && load.used < super::limits::target(load.budget);
    let due = at_once || tier > was || regular;
    if !due || out.coalesced {
        return out;
    }
    let goal = rules::goal(&load, tier);
    if goal == 0 {
        return out;
    }
    out.passed = true;
    let pass = tier.pass();
    let stretch = if tier == Tier::Over { 1 } else { state.stretch };
    let mut offered = Vec::new();
    sources.offer(
        pass.idle_ms * stretch,
        pass.idle_frames * stretch,
        &mut offered,
    );
    let chosen = rules::choose(&offered, sources.now(), tier, state.stretch, goal);
    for kind in Kind::ALL {
        let of_kind: Vec<Candidate> = chosen.iter().copied().filter(|c| c.kind == kind).collect();
        if of_kind.is_empty() {
            continue;
        }
        let gone = sources.let_go(kind, &of_kind);
        out.gone[kind as usize] = [gone.objects, gone.bytes];
        state.second[0] += gone.objects;
        for object in gone.retired {
            crate::host::retire(object);
        }
    }
    out.order = chosen;
    out
}

static TIER: AtomicU8 = AtomicU8::new(Tier::Calm as u8);

pub(crate) fn tier() -> Tier {
    Tier::of(TIER.load(Relaxed))
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    let state = State::new(std::env::var("KELVAROQ_VRAM_TRIM_COALESCE").ok().as_deref());
    if state.coalesce_calm {
        tracing::info!("vram trim: coalescing calm budget events below the target");
    }
    Mutex::new(state)
});

static AT_ONCE: AtomicBool = AtomicBool::new(false);
static THREAD: OnceLock<std::thread::Thread> = OnceLock::new();

const LET_GO: usize = 0;
const LET_GO_BYTES: usize = 1;
const MADE_AGAIN: usize = 2;
const BACK_SOON: usize = 3;
static TOTAL: [[AtomicU64; 4]; 3] = [const { [const { AtomicU64::new(0) }; 4] }; 3];
static BACK_PENDING: AtomicU64 = AtomicU64::new(0);
static PASSES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn start() {
    if !on() || THREAD.get().is_some() {
        return;
    }
    let made = std::thread::Builder::new()
        .name("kelvaroq-vram-trim".to_owned())
        .spawn(|| {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            };
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let mut said = Said::default();
            loop {
                std::thread::park_timeout(std::time::Duration::from_millis(rules::TICK_MS));
                live_tick(AT_ONCE.swap(false, Relaxed), &mut said);
            }
        });
    match made {
        Ok(handle) => {
            let _ = THREAD.set(handle.thread().clone());
        }
        Err(e) => {
            tracing::warn!(error = %e, "vram trim: its thread could not be made; nothing goes by age")
        }
    }
}

pub(crate) fn budget_moved() {
    if let Some(thread) = THREAD.get() {
        AT_ONCE.store(true, Relaxed);
        thread.unpark();
    }
}

pub(crate) fn made_again(kind: Kind, trimmed: u64) {
    let t = &TOTAL[kind as usize];
    t[MADE_AGAIN].fetch_add(1, Relaxed);
    if !rules::idle(crate::host::moment(), trimmed, rules::SOON_MS, 0) {
        t[BACK_SOON].fetch_add(1, Relaxed);
        BACK_PENDING.fetch_add(1, Relaxed);
    }
}

struct Live;

impl Sources for Live {
    fn now(&self) -> u64 {
        crate::host::moment()
    }

    fn offer(&mut self, ms: u64, frames: u64, out: &mut Vec<Candidate>) {
        let _raised = Raised::new();
        crate::textures::resource::trim_offer(ms, frames, out);
        crate::memory::shadow::trim_offer(ms, frames, out);
        crate::textures::mips::trim_offer(ms, frames, out);
    }

    fn let_go(&mut self, kind: Kind, chosen: &[Candidate]) -> Gone {
        let _raised = Raised::new();
        match kind {
            Kind::Texture => crate::textures::resource::trim_let_go(chosen),
            Kind::Buffer => crate::memory::shadow::trim_let_go(chosen),
            Kind::KeptHeap => crate::textures::mips::trim_let_go(chosen),
        }
    }
}

struct Raised(bool);

impl Raised {
    fn new() -> Self {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_NORMAL,
        };
        let on = lock_priority();
        if on {
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) };
        }
        Self(on)
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        if self.0 {
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        }
    }
}

fn lock_priority() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = lock_priority_of(std::env::var("KELVAROQ_TRIM_LOCK_PRIORITY").ok().as_deref());
        tracing::info!(
            on,
            "vram trim: its thread runs {} while it holds the sources' locks (KELVAROQ_TRIM_LOCK_PRIORITY{})",
            if on { "at normal priority" } else { "below normal" },
            if on { "=0: below normal, as before" } else { "=0" }
        );
        on
    })
}

fn lock_priority_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

#[derive(Default)]
struct Said {
    ticks: u64,
    coalesced: u64,
    totals: [[u64; 2]; 3],
    made: [u64; 2],
}

fn live_tick(at_once: bool, said: &mut Said) {
    let figures = if at_once {
        super::figures_now()
    } else {
        super::figures()
    };
    if at_once && super::adjusting() {
        return;
    }
    let load = figures.map(|f| Load {
        used: f.used,
        kept: super::pressure::cache_bytes().min(f.used),
        budget: f.budget,
    });
    let back = BACK_PENDING.swap(0, Relaxed);
    let began = std::time::Instant::now();
    let (tick, stretch) = {
        let mut state = STATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            step(&mut state, load, &mut Live, at_once, back),
            state.stretch(),
        )
    };
    let tier = tick.tier.unwrap_or(Tier::Calm);
    TIER.store(tier as u8, Relaxed);
    if tick.passed {
        PASSES[0].fetch_add(1, Relaxed);
        PASSES[2].fetch_max(began.elapsed().as_micros() as u64, Relaxed);
    }
    if tick.coalesced {
        said.coalesced += 1;
    } else if at_once {
        PASSES[1].fetch_add(1, Relaxed);
    }
    for kind in Kind::ALL {
        let [n, bytes] = tick.gone[kind as usize];
        TOTAL[kind as usize][LET_GO].fetch_add(n, Relaxed);
        TOTAL[kind as usize][LET_GO_BYTES].fetch_add(bytes, Relaxed);
    }
    said.ticks += 1;
    let changed = tick.was != tick.tier;
    let anything = Kind::ALL
        .iter()
        .any(|&k| TOTAL[k as usize][LET_GO].load(Relaxed) != said.totals[k as usize][0]);
    let active = anything || tier != Tier::Calm || said.coalesced != 0;
    if changed || (said.ticks >= 30_000 / rules::TICK_MS && active) {
        said.ticks = 0;
        line(tier, tick.was.unwrap_or(Tier::Calm), load, stretch, said);
    }
}

fn line(tier: Tier, was: Tier, load: Option<Load>, stretch: u64, said: &mut Said) {
    let mb = |b: u64| b >> 20;
    let pass = tier.pass();
    let mut since = Vec::new();
    for kind in Kind::ALL {
        let t = &TOTAL[kind as usize];
        let now = [t[LET_GO].load(Relaxed), t[LET_GO_BYTES].load(Relaxed)];
        let before = said.totals[kind as usize];
        since.push(format!(
            "{} {} ({} MB)",
            kind.name(),
            now[0] - before[0],
            mb(now[1] - before[1])
        ));
        said.totals[kind as usize] = now;
    }
    let made = [MADE_AGAIN, BACK_SOON].map(|i| {
        Kind::ALL
            .iter()
            .map(|&k| TOTAL[k as usize][i].load(Relaxed))
            .sum::<u64>()
    });
    let passes = PASSES[0].swap(0, Relaxed);
    let moved = PASSES[1].swap(0, Relaxed);
    let longest = PASSES[2].swap(0, Relaxed);
    let coalesced = std::mem::take(&mut said.coalesced);
    if coalesced != 0 {
        tracing::info!("vram trim: {coalesced} calm budget events coalesced since the last line");
    }
    let l = load.unwrap_or(Load {
        used: 0,
        kept: 0,
        budget: 0,
    });
    tracing::info!(
        "vram trim: tier {}{}; the demand {} % of a budget of {} MB (the use {} MB, of it kept mip textures {} MB); \
         idle age {} s and {} frames, stretched x{}; since the last line: {} passes (the longest {} us), {} at a change \
         of the budget; let go: {}; made again {} ({} within {} s of their let-go); since the start made again {} ({} \
         soon) (KELVAROQ_VRAM_TRIM)",
        tier.name(),
        if tier != was {
            format!(" (was {})", was.name())
        } else {
            String::new()
        },
        l.demand_pct(),
        mb(l.budget),
        mb(l.used),
        mb(l.kept),
        pass.idle_ms * if tier == Tier::Over { 1 } else { stretch } / 1000,
        pass.idle_frames * if tier == Tier::Over { 1 } else { stretch },
        stretch,
        passes,
        longest,
        moved,
        since.join(", "),
        made[0] - said.made[0],
        made[1] - said.made[1],
        rules::SOON_MS / 1000,
        made[0],
        made[1],
    );
    said.made = made;
}

pub(crate) fn text() -> String {
    if !on() {
        return String::new();
    }
    let kinds = Kind::ALL
        .iter()
        .map(|&k| {
            let t = &TOTAL[k as usize];
            format!(
                "{} {} ({} MB, {} made again, {} soon)",
                k.name(),
                t[LET_GO].load(Relaxed),
                t[LET_GO_BYTES].load(Relaxed) >> 20,
                t[MADE_AGAIN].load(Relaxed),
                t[BACK_SOON].load(Relaxed)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "; the VRAM trim (KELVAROQ_VRAM_TRIM) at tier {}, let go since the start: {kinds}",
        tier().name()
    )
}
