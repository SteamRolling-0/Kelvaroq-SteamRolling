// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::memory::card_budget::pressure;

pub(super) mod load;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Limit {
    #[default]
    Unknown,
    FrameCap,
    Gpu,
    Vram,
    Ram,
    Cpu,
}

impl Limit {
    pub const fn index(self) -> usize {
        self as usize
    }

    const fn of_index(i: u8) -> Limit {
        match i {
            1 => Limit::FrameCap,
            2 => Limit::Gpu,
            3 => Limit::Vram,
            4 => Limit::Ram,
            5 => Limit::Cpu,
            _ => Limit::Unknown,
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            Limit::Unknown => "unknown",
            Limit::FrameCap => "frame limit",
            Limit::Gpu => "graphics card",
            Limit::Vram => "video memory",
            Limit::Ram => "system memory",
            Limit::Cpu => "processor",
        }
    }
}

pub const BUSY_ENTER: f32 = 0.80;
pub const BUSY_LEAVE: f32 = 0.75;
pub const CAP_HELD: f32 = 0.97;
pub const WINDOW: usize = 4;
pub const MAJORITY: usize = 3;
const ROUND: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Round {
    pub fps: f32,
    pub frame_ms: f32,
    pub busy: Option<f32>,
    pub world: bool,
    pub cap: Option<u32>,
    pub vram_short: bool,
    pub ram_short: bool,
}

pub fn classify(r: &Round, shown: Limit) -> Limit {
    classify_with(r, shown, gpu_first())
}

fn classify_with(r: &Round, shown: Limit, gpu_first: bool) -> Limit {
    if !r.world
        || !r.fps.is_finite()
        || r.fps <= 0.0
        || !r.frame_ms.is_finite()
        || r.frame_ms <= 0.0
    {
        return Limit::Unknown;
    }
    if r.cap
        .is_some_and(|cap| cap > 0 && r.fps >= CAP_HELD * cap as f32)
    {
        return Limit::FrameCap;
    }
    if r.vram_short {
        return Limit::Vram;
    }
    let threshold = match (gpu_first, shown) {
        (true, Limit::Gpu) => BUSY_LEAVE,
        (true, _) => BUSY_ENTER,
        (false, Limit::Gpu) => 0.80,
        (false, _) => 0.90,
    };
    let busy = r
        .busy
        .filter(|&b| !gpu_first || (b.is_finite() && b >= 0.0));
    if busy.is_some_and(|b| b >= threshold) {
        return Limit::Gpu;
    }
    if r.ram_short {
        return Limit::Ram;
    }
    if busy.is_some() {
        Limit::Cpu
    } else {
        Limit::Unknown
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Judge {
    recent: [Limit; WINDOW],
    filled: usize,
    shown: Limit,
}

impl Judge {
    pub const fn new() -> Judge {
        Judge {
            recent: [Limit::Unknown; WINDOW],
            filled: 0,
            shown: Limit::Unknown,
        }
    }

    pub const fn shown(&self) -> Limit {
        self.shown
    }

    pub fn push(&mut self, round: &Round) -> Limit {
        self.push_with(round, gpu_first())
    }

    fn push_with(&mut self, round: &Round, gpu_first: bool) -> Limit {
        let limit = classify_with(round, self.shown, gpu_first);
        self.recent.rotate_left(1);
        self.recent[WINDOW - 1] = limit;
        self.filled = (self.filled + 1).min(WINDOW);
        if self.filled == WINDOW {
            let held = |l: Limit| self.recent.iter().filter(|&&r| r == l).count();
            let majority = [
                Limit::FrameCap,
                Limit::Gpu,
                Limit::Vram,
                Limit::Ram,
                Limit::Cpu,
                Limit::Unknown,
            ]
            .into_iter()
            .find(|&l| held(l) >= MAJORITY);
            if let Some(l) = majority {
                self.shown = l;
            }
        }
        if gpu_first && limit == Limit::Unknown && self.shown == Limit::Cpu {
            *self = Self::new();
        }
        self.shown
    }
}

impl Default for Judge {
    fn default() -> Self {
        Judge::new()
    }
}

pub(super) fn gpu_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LIMITER_GPU_FIRST").is_none_or(|v| v != "0"))
}

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_LIMITER_HINT")
            .ok()
            .is_some_and(|v| v.trim() == "1")
    })
}

static CAP: AtomicU32 = AtomicU32::new(0);
static WORLD: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicU8 = AtomicU8::new(0);
static ASK: AtomicU8 = AtomicU8::new(0);
const ASK_ROUNDS: u8 = 8;

pub fn set_cap(cap: Option<u32>) {
    CAP.store(cap.unwrap_or(0), Relaxed);
}

pub(crate) fn world(in_world: bool) {
    WORLD.store(in_world, Relaxed);
}

struct Live {
    judge: Judge,
    since: Option<Instant>,
    frames: u32,
}

static LIVE: Mutex<Live> = Mutex::new(Live {
    judge: Judge::new(),
    since: None,
    frames: 0,
});

pub(super) fn current() -> Option<Limit> {
    if !enabled() {
        return None;
    }
    ASK.store(ASK_ROUNDS, Relaxed);
    Some(verdict())
}

fn verdict() -> Limit {
    Limit::of_index(SHOWN.load(Relaxed))
}

pub(super) fn benchmark(panel: Option<Limit>) -> Option<Limit> {
    if gpu_first() { Some(verdict()) } else { panel }
}

pub(crate) fn shown() -> Option<Limit> {
    enabled().then(verdict)
}

fn measuring_run() -> bool {
    static BENCH: OnceLock<bool> = OnceLock::new();
    *BENCH.get_or_init(|| gpu_first() && super::bench::run_dir().is_some())
}

pub(super) fn tick() {
    let panel = enabled() && (super::perf::visible() || ASK.load(Relaxed) > 0);
    if !measuring_run() && !panel {
        return;
    }
    let now = Instant::now();
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(since) = live.since else {
        live.since = Some(now);
        live.frames = 0;
        return;
    };
    live.frames += 1;
    let elapsed = now.duration_since(since);
    if elapsed < ROUND {
        return;
    }
    if elapsed > 3 * ROUND {
        live.judge = Judge::new();
        live.since = Some(now);
        live.frames = 0;
        SHOWN.store(0, Relaxed);
        return;
    }
    let seconds = elapsed.as_secs_f32();
    let (fps, frame_ms) = (
        live.frames as f32 / seconds,
        seconds * 1000.0 / live.frames as f32,
    );
    live.since = Some(now);
    live.frames = 0;
    let busy = if gpu_first() {
        load::share(now, frame_ms)
    } else {
        super::perf::card_time()[0]
            .map(|ms| ms / frame_ms)
            .or_else(|| super::perf::per_second()[2].map(|percent| percent / 100.0))
    };
    let room_short = crate::memory::commit::room().pressed();
    let round = Round {
        fps,
        frame_ms,
        busy,
        world: WORLD.load(Relaxed),
        cap: Some(CAP.load(Relaxed)).filter(|&c| c > 0),
        vram_short: pressure::vram_short(),
        ram_short: pressure::warning() == Some(pressure::Warning::CommitFull) || room_short,
    };
    let before = live.judge.shown();
    let after = live.judge.push(&round);
    SHOWN.store(after as u8, Relaxed);
    drop(live);
    let _ = ASK.fetch_update(Relaxed, Relaxed, |a| a.checked_sub(1));
    if after != before {
        tracing::info!(
            "limiter: {} (was {}); last round {fps:.1} fps, card busy {}, cap {:?}, vram short {}, ram short {}",
            after.word(),
            before.word(),
            busy.map_or_else(|| "n/a".to_owned(), |b| format!("{:.0}%", b * 100.0)),
            round.cap,
            round.vram_short,
            round.ram_short
        );
    }
}
