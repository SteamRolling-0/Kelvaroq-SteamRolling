// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::{
    ALLOCATOR, kelvaroq_d3d12ma_drop_ahead, kelvaroq_d3d12ma_make_ahead, kelvaroq_d3d12ma_pool,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Report,
}

pub(crate) fn mode_of(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("0") => Mode::Off,
        Some(v) if v.eq_ignore_ascii_case("report") => Mode::Report,
        _ => Mode::On,
    }
}

pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = mode_of(std::env::var("KELVAROQ_TEXTURE_HEAP_AHEAD").ok().as_deref());
        tracing::info!(
            ?mode,
            "texture heaps made ahead: {} (KELVAROQ_TEXTURE_HEAP_AHEAD: unset or 1 on, 0 off, report counts only): every \
             {} ms a thread of the layer's below the normal priority holds one heap ahead for each pool of the \
             streamed textures whose free space is under {} MB or what its pieces grew by in the last {} s, while the \
             card's budget and its physical room let the heaps grow; a placement with no room takes it",
            match mode {
                Mode::Off => "off, every heap made on the placing thread",
                Mode::On => "on",
                Mode::Report => "counted only",
            },
            EVERY.as_millis(),
            LEAST_FREE >> 20,
            WINDOW.as_secs()
        );
        mode
    })
}

pub(crate) const EVERY: Duration = Duration::from_millis(50);
pub(crate) const LEAST_FREE: u64 = 48 << 20;
pub(crate) const WINDOW: Duration = Duration::from_secs(2);
pub(crate) const POOLS: [usize; 4] = [0, 2, 3, 4];

pub(crate) fn wanted(free: u64, grew: u64, placed: bool, held: bool) -> bool {
    !held && (placed || free < LEAST_FREE.max(grew))
}

#[derive(Default)]
pub(crate) struct Window {
    samples: VecDeque<(Duration, u64, u64)>,
}

impl Window {
    pub(crate) fn push(&mut self, at: Duration, taken: u64, placed: u64) -> (u64, bool) {
        while self
            .samples
            .front()
            .is_some_and(|s| at.saturating_sub(s.0) > WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((at, taken, placed));
        let first = self.samples.front().copied().unwrap_or((at, taken, placed));
        (taken.saturating_sub(first.1), placed > first.2)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pool {
    pub(crate) block: u64,
    pub(crate) held: u64,
    pub(crate) taken: u64,
    pub(crate) ahead: bool,
}

impl Pool {
    pub(crate) fn free(&self) -> u64 {
        self.held
            .saturating_sub(self.taken)
            .saturating_sub(if self.ahead { self.block } else { 0 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Did {
    Nothing,
    Counted,
    Refused,
    Made(bool),
    NotMade,
    Dropped,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    pub(crate) mode: Mode,
    pub(crate) pool: Pool,
    pub(crate) grew: u64,
    pub(crate) placed: bool,
    pub(crate) pressed: bool,
}

pub(crate) fn look<H>(
    seen: Seen,
    room: impl FnOnce(u64) -> Option<H>,
    make: impl FnOnce() -> Option<bool>,
    give_back: impl FnOnce() -> bool,
) -> Did {
    let Seen {
        mode,
        pool,
        grew,
        placed,
        pressed,
    } = seen;
    if mode == Mode::Off || pool.block == 0 {
        return Did::Nothing;
    }
    if pressed {
        return if pool.ahead && give_back() {
            Did::Dropped
        } else {
            Did::Nothing
        };
    }
    if !wanted(pool.free(), grew, placed, pool.ahead) {
        return Did::Nothing;
    }
    if mode == Mode::Report {
        return Did::Counted;
    }
    let Some(hold) = room(pool.block) else {
        return Did::Refused;
    };
    let made = make();
    std::mem::drop(hold);
    made.map_or(Did::NotMade, Did::Made)
}

const MADE: usize = 0;
const MADE_SPARE: usize = 1;
const REFUSED: usize = 2;
const COUNTED: usize = 3;
const TAKEN: usize = 4;
const DROPPED: usize = 5;
const PLACED: usize = 6;
const PLACED_SLOW: usize = 7;
const OWN: usize = 8;
const COUNTS: usize = 9;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static TOTAL: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static LONGEST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static PLACED_BY_POOL: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
    TOTAL[what].fetch_add(n, Relaxed);
}

pub(super) fn made_placing(pool: usize, took: Duration, own: bool) {
    let us = took.as_micros() as u64;
    if own {
        add(OWN, 1);
    } else {
        add(PLACED, 1);
        if let Some(c) = PLACED_BY_POOL.get(pool) {
            c.fetch_add(1, Relaxed);
        }
    }
    if took > SLOW {
        add(PLACED_SLOW, 1);
    }
    LONGEST[1].fetch_max(us, Relaxed);
}

pub(super) fn taken(_pool: usize) {
    add(TAKEN, 1);
}

const SLOW: Duration = Duration::from_millis(20);

pub(crate) fn totals() -> [u64; 4] {
    [
        TOTAL[MADE].load(Relaxed),
        TOTAL[TAKEN].load(Relaxed),
        TOTAL[PLACED].load(Relaxed),
        TOTAL[PLACED_SLOW].load(Relaxed),
    ]
}

fn figures(at: usize) -> Option<Pool> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut block, mut held, mut taken, mut ahead) = (0u64, 0u64, 0u64, 0i32);
    unsafe {
        kelvaroq_d3d12ma_pool(
            allocator.0,
            at as i32,
            &mut block,
            &mut held,
            &mut taken,
            &mut ahead,
        )
    };
    Some(Pool {
        block,
        held,
        taken,
        ahead: ahead != 0,
    })
}

fn make(at: usize) -> Option<bool> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let mut made = 0i32;
    let start = Instant::now();
    let hr = unsafe { kelvaroq_d3d12ma_make_ahead(allocator.0, at as i32, &mut made) };
    LONGEST[0].fetch_max(start.elapsed().as_micros() as u64, Relaxed);
    (hr.is_ok() && hr.0 == 0).then_some(made != 0)
}

fn drop_ahead(at: usize) -> bool {
    let Some(allocator) = ALLOCATOR.get().and_then(Option::as_ref) else {
        return false;
    };
    unsafe { kelvaroq_d3d12ma_drop_ahead(allocator.0, at as i32) != 0 }
}

pub(super) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    STARTED.get_or_init(|| {
        let made = std::thread::Builder::new().name("kelvaroq-heap-ahead".to_owned()).spawn(move || {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            run(mode);
        });
        if let Err(e) = made {
            tracing::warn!(error = %e, "texture heaps made ahead: no thread, every heap made on the placing thread");
        }
    });
}

fn run(mode: Mode) {
    let start = Instant::now();
    let mut history: [Window; 5] = Default::default();
    let mut said = Instant::now();
    loop {
        std::thread::sleep(EVERY);
        let pressed = crate::memory::card_budget::ahead_pressed();
        for at in POOLS {
            let Some(pool) = figures(at) else { continue };
            let (grew, placed) = history[at].push(
                start.elapsed(),
                pool.taken,
                PLACED_BY_POOL[at].load(Relaxed),
            );
            match look(
                Seen {
                    mode,
                    pool,
                    grew,
                    placed,
                    pressed,
                },
                crate::memory::card_budget::ahead_hold,
                || make(at),
                || drop_ahead(at),
            ) {
                Did::Nothing | Did::NotMade => {}
                Did::Counted => add(COUNTED, 1),
                Did::Refused => add(REFUSED, 1),
                Did::Made(true) => add(MADE, 1),
                Did::Made(false) => add(MADE_SPARE, 1),
                Did::Dropped => add(DROPPED, 1),
            }
        }
        if said.elapsed() >= LINE_EVERY {
            said = Instant::now();
            say(mode);
        }
    }
}

const LINE_EVERY: Duration = Duration::from_secs(10);

fn say(mode: Mode) {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let [ahead_us, placed_us] = [0, 1].map(|i| LONGEST[i].swap(0, Relaxed));
    if c.iter().all(|&n| n == 0) {
        return;
    }
    tracing::info!("{}", line_of(mode, &c, ahead_us, placed_us));
}

fn line_of(mode: Mode, c: &[u64; COUNTS], ahead_us: u64, placed_us: u64) -> String {
    let ms = |us: u64| format!("{}.{}", us / 1000, us % 1000 / 100);
    format!(
        "texture heaps made ahead (KELVAROQ_TEXTURE_HEAP_AHEAD {}), the last {} s: {} new heaps made ahead on the layer's \
         thread and {} spares held (the longest {} ms), {} refused by the card's budget, {} wanted and counted only, {} \
         taken by a placement, {} given back under pressure; made by a placement on its own thread: {} heaps of the \
         pools and {} heaps of a texture's own, {} of them over {} ms, the longest {} ms",
        match mode {
            Mode::Off => "off",
            Mode::On => "on",
            Mode::Report => "report",
        },
        LINE_EVERY.as_secs(),
        c[MADE],
        c[MADE_SPARE],
        ms(ahead_us),
        c[REFUSED],
        c[COUNTED],
        c[TAKEN],
        c[DROPPED],
        c[PLACED],
        c[OWN],
        c[PLACED_SLOW],
        SLOW.as_millis(),
        ms(placed_us),
    )
}

pub(crate) fn line() -> String {
    let [made, taken, placed, slow] = totals();
    format!(
        "; texture heaps made ahead {}: since the start {made} made ahead, {taken} taken by a placement, {placed} made by \
         a placement on its own thread ({slow} over {} ms)",
        match mode() {
            Mode::Off => "off",
            Mode::On => "on",
            Mode::Report => "counted only",
        },
        SLOW.as_millis()
    )
}
