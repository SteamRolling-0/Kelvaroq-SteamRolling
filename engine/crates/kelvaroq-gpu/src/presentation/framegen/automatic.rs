// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::dlssfg;

pub const WINDOW_S: f64 = 10.0;
pub const SUSPEND_UNDER_FPS: f64 = 30.0;
pub const SUSPEND_AFTER: u32 = 3;
pub const REARM_FROM_FPS: f64 = 40.0;
pub const REARM_AFTER: u32 = 2;

const FOOTPRINT_4K_MB: u64 = 630;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Generating,
    Suspended,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Off => "off",
            State::Generating => "generating",
            State::Suspended => "suspended",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    LowBase,
    VramShort,
    Rearmed,
}

impl Reason {
    pub fn word(self) -> &'static str {
        match self {
            Reason::LowBase => "low_base",
            Reason::VramShort => "vram_short",
            Reason::Rearmed => "rearmed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub free_mb: i64,
    pub reserve_mb: u64,
}

impl Room {
    pub(crate) fn of(f: &crate::memory::card_budget::Figures) -> Room {
        const MB: i64 = 1 << 20;
        Room {
            free_mb: (f.budget as i64 - f.used as i64) / MB,
            reserve_mb: (f.budget - f.target()) >> 20,
        }
    }

    pub fn holds(self, footprint_mb: u64) -> bool {
        self.free_mb >= (self.reserve_mb + footprint_mb) as i64
    }
}

pub fn footprint_mb(output: [u32; 2]) -> u64 {
    let pixels = u64::from(output[0]) * u64::from(output[1]);
    (FOOTPRINT_4K_MB * pixels).div_ceil(3840 * 2160)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Suspended { base: f64 },
    Short { base: f64, room: Option<Room> },
    Rearmed { base: f64, room: Option<Room> },
    LetGo,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machine {
    rates: Vec<f32>,
    length: f64,
    low: u32,
    high: u32,
    suspended: bool,
    reason: Option<Reason>,
    base: Option<f64>,
    suspended_s: f64,
}

impl Machine {
    pub const fn new() -> Machine {
        Machine {
            rates: Vec::new(),
            length: 0.0,
            low: 0,
            high: 0,
            suspended: false,
            reason: None,
            base: None,
            suspended_s: 0.0,
        }
    }

    pub fn suspended(&self) -> bool {
        self.suspended
    }

    pub fn reason(&self) -> Option<Reason> {
        self.reason
    }

    pub fn base(&self) -> Option<f64> {
        self.base
    }

    pub fn suspended_s(&self) -> u64 {
        self.suspended_s as u64
    }

    pub fn let_go(&mut self) -> bool {
        let was = self.suspended;
        *self = Machine {
            suspended_s: self.suspended_s,
            ..Machine::new()
        };
        was
    }

    pub fn second(
        &mut self,
        active: bool,
        (fps, seconds, world): (f64, f64, bool),
        room: impl FnOnce() -> Option<Room>,
        footprint_mb: u64,
    ) -> Option<Change> {
        if !active {
            return self.let_go().then_some(Change::LetGo);
        }
        if self.suspended {
            self.suspended_s += seconds;
        }
        if !world {
            return None;
        }
        self.rates.push(fps as f32);
        self.length += seconds;
        if self.length < WINDOW_S {
            return None;
        }
        let base = median(&mut self.rates);
        self.rates.clear();
        self.length = 0.0;
        self.base = Some(base);
        if !self.suspended {
            self.low = if base < SUSPEND_UNDER_FPS {
                self.low + 1
            } else {
                0
            };
            if self.low < SUSPEND_AFTER {
                return None;
            }
            (self.suspended, self.reason, self.low, self.high) =
                (true, Some(Reason::LowBase), 0, 0);
            return Some(Change::Suspended { base });
        }
        if base < REARM_FROM_FPS {
            self.high = 0;
            self.reason = Some(Reason::LowBase);
            return None;
        }
        self.high += 1;
        if self.high < REARM_AFTER {
            return None;
        }
        let room = room();
        if room.is_none_or(|r| r.holds(footprint_mb)) {
            (self.suspended, self.reason, self.low, self.high) =
                (false, Some(Reason::Rearmed), 0, 0);
            return Some(Change::Rearmed { base, room });
        }
        let first = self.reason != Some(Reason::VramShort);
        self.reason = Some(Reason::VramShort);
        first.then_some(Change::Short { base, room })
    }
}

fn median(rates: &mut [f32]) -> f64 {
    rates.sort_unstable_by(f32::total_cmp);
    let n = rates.len();
    if n % 2 == 1 {
        f64::from(rates[n / 2])
    } else {
        (f64::from(rates[n / 2 - 1]) + f64::from(rates[n / 2])) / 2.0
    }
}

static SETTING: AtomicBool = AtomicBool::new(false);
static MACHINE: Mutex<Machine> = Mutex::new(Machine::new());
static HOLDING: AtomicBool = AtomicBool::new(false);

fn machine() -> std::sync::MutexGuard<'static, Machine> {
    MACHINE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn forced_of(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    }
}

pub fn forced() -> Option<bool> {
    static FORCED: OnceLock<Option<bool>> = OnceLock::new();
    *FORCED.get_or_init(|| forced_of(std::env::var("KELVAROQ_FG_AUTO").ok().as_deref()))
}

pub fn on() -> bool {
    in_force(forced(), SETTING.load(Relaxed))
}

pub fn in_force(forced: Option<bool>, setting: bool) -> bool {
    forced.unwrap_or(setting)
}

pub fn set_setting(asked: bool) {
    if SETTING.swap(asked, Relaxed) != asked {
        tracing::info!(
            on = on(),
            asked,
            "frame generation: the automatic mode set (KELVAROQ_FG_AUTO=0 or 1 over the file)"
        );
    }
    if !on() {
        let_go();
    }
}

pub fn holding() -> bool {
    HOLDING.load(Relaxed) && on()
}

pub fn suspension() -> Option<Reason> {
    if !holding() {
        return None;
    }
    Some(suspension_of(machine().reason()))
}

pub fn suspension_of(reason: Option<Reason>) -> Reason {
    match reason {
        Some(Reason::VramShort) => Reason::VramShort,
        _ => Reason::LowBase,
    }
}

pub(crate) fn let_go() {
    let mut m = machine();
    if m.let_go() {
        HOLDING.store(false, Relaxed);
        tracing::info!(
            "frame generation: the automatic mode lets go: frames as the player asks for them"
        );
    }
}

fn room_now() -> Option<Room> {
    crate::memory::card_budget::figures().map(|f| Room::of(&f))
}

pub(crate) fn second(fps: f64, seconds: f64, world: bool) {
    let active = on() && dlssfg::requested();
    let footprint = footprint_mb(crate::presentation::upscale::dlss::output_size());
    let mut m = machine();
    let change = m.second(active, (fps, seconds, world), room_now, footprint);
    HOLDING.store(m.suspended(), Relaxed);
    drop(m);
    let room = |r: Option<Room>| {
        r.map_or_else(
            || "no figures".to_owned(),
            |r| format!("{} MB free, {} MB of reserve", r.free_mb, r.reserve_mb),
        )
    };
    match change {
        Some(Change::Suspended { base }) => tracing::info!(
            "frame generation: suspended by the automatic mode: the title's own rate {base:.1} fps, under \
             {SUSPEND_UNDER_FPS} fps for {SUSPEND_AFTER} windows of {WINDOW_S} s in the world; card {}; asked again at \
             {REARM_FROM_FPS} fps for {REARM_AFTER} windows with {footprint} MB of room over the reserve",
            room(room_now())
        ),
        Some(Change::Short { base, room: r }) => tracing::info!(
            "frame generation: stays suspended: the title's own rate {base:.1} fps holds, the card lacks room ({}; \
             {footprint} MB asked over the reserve)",
            room(r)
        ),
        Some(Change::Rearmed { base, room: r }) => tracing::info!(
            "frame generation: asked again by the automatic mode: the title's own rate {base:.1} fps for {REARM_AFTER} \
             windows; card {}",
            room(r)
        ),
        Some(Change::LetGo) => {
            tracing::info!(
                "frame generation: the automatic mode lets go: frames as the player asks for them"
            )
        }
        None => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub setting: bool,
    pub state: State,
    pub reason: Option<Reason>,
    pub base_fps: Option<f64>,
    pub suspended_s: u64,
}

pub fn report_of(on: bool, asked: bool, m: &Machine) -> Report {
    let state = match (on && asked, m.suspended()) {
        (false, _) => State::Off,
        (true, true) => State::Suspended,
        (true, false) => State::Generating,
    };
    Report {
        setting: on,
        state,
        reason: if state == State::Off {
            None
        } else {
            m.reason()
        },
        base_fps: if state == State::Off { None } else { m.base() },
        suspended_s: m.suspended_s(),
    }
}

pub fn report() -> Report {
    report_of(on(), dlssfg::requested(), &machine())
}

#[cfg(test)]
pub(super) fn kept<T>(f: impl FnOnce() -> T) -> T {
    let setting = SETTING.load(Relaxed);
    let was = std::mem::replace(&mut *machine(), Machine::new());
    let out = f();
    SETTING.store(setting, Relaxed);
    *machine() = was;
    HOLDING.store(machine().suspended(), Relaxed);
    out
}
