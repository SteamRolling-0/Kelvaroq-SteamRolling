// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub const MOST: u8 = 4;

pub const FAR_MOST: u8 = 2;

pub(crate) fn near_by(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub fn most() -> u8 {
    static MOST_NOW: OnceLock<u8> = OnceLock::new();
    *MOST_NOW.get_or_init(|| {
        if near_by(std::env::var("KELVAROQ_SMALL_PROFILE_NEAR").ok().as_deref()) {
            MOST
        } else {
            FAR_MOST
        }
    })
}

pub fn band_drop(level: u8, band: u32) -> u32 {
    match level {
        0 => 0,
        1 => u32::from(band <= 1),
        2 => u32::from(band <= 2),
        3 if band <= 1 => 2,
        3 => 1,
        _ => 2,
    }
}

pub(crate) const HOT_S: u32 = 5;
pub(crate) const SLOW_S: u32 = 15;
pub(crate) const SETTLE_S: u32 = 10;
pub(crate) const CALM_S: u32 = 30;
pub(crate) const WINDOW_S: usize = 10;
pub(crate) const FRAME_MS: f32 = 1000.0 / 30.0;
pub(crate) const SLOW_MS: f32 = 1.0;
pub(crate) const HEADROOM_MS: f32 = 2.0;
pub(crate) const MIN_GAIN_MS: f32 = 1.0;
pub(crate) const BLOCK_S: u32 = 300;
pub(crate) const ROOM_MARGIN: u64 = 256 << 20;
pub(crate) const UNMEASURED_SAVING: u64 = 512 << 20;
pub(crate) const MOVED_PRESSING: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    Memory,
    CardTime,
}

impl Cause {
    fn name(self) -> &'static str {
        match self {
            Cause::Memory => "video memory",
            Cause::CardTime => "card time",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sample {
    pub(crate) used: u64,
    pub(crate) target: u64,
    pub(crate) over: bool,
    pub(crate) moved: u64,
    pub(crate) giving: bool,
    pub(crate) commit: bool,
    pub(crate) busy_ms: Option<f32>,
}

impl Sample {
    pub(crate) fn pressing(&self) -> bool {
        self.over
            || (self.giving && self.moved >= MOVED_PRESSING)
            || (self.commit && self.used > self.target)
    }
}

#[derive(Clone, Copy, Debug)]
struct Taken {
    cause: Cause,
    used_before: u64,
    busy_before: Option<f32>,
    saved: Option<u64>,
    gain: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    Stay,
    Up(Cause),
    Down,
    Revert,
}

#[derive(Debug)]
pub(crate) struct Controller {
    taken: Vec<Taken>,
    since: u32,
    hot: u32,
    slow: u32,
    calm: u32,
    clock: u32,
    blocked_until: u32,
    misses: u32,
    measured: bool,
    busy: VecDeque<f32>,
    card_time: bool,
    most: u8,
}

impl Default for Controller {
    fn default() -> Self {
        Self {
            taken: Vec::new(),
            since: SETTLE_S,
            hot: 0,
            slow: 0,
            calm: 0,
            clock: 0,
            blocked_until: 0,
            misses: 0,
            measured: true,
            busy: VecDeque::new(),
            card_time: false,
            most: FAR_MOST,
        }
    }
}

impl Controller {
    pub(crate) fn with(card_time: bool, most: u8) -> Self {
        Self {
            card_time,
            most: most.min(MOST),
            ..Self::default()
        }
    }

    pub(crate) fn step(&self) -> u8 {
        self.taken.len() as u8
    }

    fn busy_mean(&self) -> Option<f32> {
        (self.busy.len() * 4 >= WINDOW_S * 3)
            .then(|| self.busy.iter().sum::<f32>() / self.busy.len() as f32)
    }

    pub(crate) fn second(&mut self, s: &Sample) -> Move {
        self.clock = self.clock.saturating_add(1);
        self.since = self.since.saturating_add(1);
        if let Some(b) = s.busy_ms.filter(|b| b.is_finite() && *b > 0.0) {
            self.busy.push_back(b);
            if self.busy.len() > WINDOW_S {
                self.busy.pop_front();
            }
        }
        let busy = self.busy_mean();
        let pressing = s.pressing();
        self.hot = if pressing {
            self.hot.saturating_add(1)
        } else {
            0
        };
        self.slow = if busy.is_some_and(|b| b > FRAME_MS + SLOW_MS) {
            self.slow.saturating_add(1)
        } else {
            0
        };

        if !self.measured && self.since >= SETTLE_S {
            self.measured = true;
            if let Some(t) = self.taken.last_mut() {
                t.saved = Some(t.used_before.saturating_sub(s.used));
                t.gain = match (t.busy_before, busy) {
                    (Some(before), Some(now)) => Some(before - now),
                    _ => None,
                };
                if t.cause == Cause::CardTime && !pressing && t.gain.is_none_or(|g| g < MIN_GAIN_MS)
                {
                    self.taken.pop();
                    self.blocked_until = self.clock + (BLOCK_S << self.misses.min(4));
                    self.misses = self.misses.saturating_add(1);
                    self.changed();
                    return Move::Revert;
                }
                if t.cause == Cause::CardTime {
                    self.misses = 0;
                }
            }
        }
        if self.since < SETTLE_S {
            return Move::Stay;
        }

        let card_time = self.card_time;
        let room_for_last = self.taken.last().is_some_and(|t| {
            let need = t.saved.filter(|&b| b > 0).unwrap_or(UNMEASURED_SAVING) + ROOM_MARGIN;
            let room = s.target.saturating_sub(s.used) >= need;
            let time = match (busy, t.cause) {
                (_, Cause::Memory) if !card_time => true,
                (Some(b), _) => b + t.gain.unwrap_or(0.0).max(0.0) <= FRAME_MS - HEADROOM_MS,
                (None, Cause::Memory) => true,
                (None, Cause::CardTime) => false,
            };
            room && time
        });
        self.calm = if !pressing && room_for_last {
            self.calm.saturating_add(1)
        } else {
            0
        };

        if self.step() < self.most {
            let cause = if self.hot >= HOT_S {
                Some(Cause::Memory)
            } else if self.card_time && self.slow >= SLOW_S && self.clock >= self.blocked_until {
                Some(Cause::CardTime)
            } else {
                None
            };
            if let Some(cause) = cause {
                self.taken.push(Taken {
                    cause,
                    used_before: s.used,
                    busy_before: busy,
                    saved: None,
                    gain: None,
                });
                self.measured = false;
                self.changed();
                return Move::Up(cause);
            }
        }
        if !self.taken.is_empty() && self.calm >= CALM_S {
            self.taken.pop();
            self.changed();
            return Move::Down;
        }
        Move::Stay
    }

    pub(crate) fn clear(&mut self) {
        self.taken.clear();
        self.changed();
    }

    fn changed(&mut self) {
        self.since = 0;
        self.hot = 0;
        self.slow = 0;
        self.calm = 0;
    }
}

pub(crate) fn armed_by(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off")
    )
}

pub(crate) fn card_time_by(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub fn card_time_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        card_time_by(
            std::env::var("KELVAROQ_SMALL_PROFILE_CARD_TIME")
                .ok()
                .as_deref(),
        )
    })
}

pub fn armed() -> bool {
    static ARMED: OnceLock<bool> = OnceLock::new();
    *ARMED.get_or_init(|| {
        let on = armed_by(std::env::var("KELVAROQ_SMALL_PROFILE").ok().as_deref());
        tracing::info!(
            on,
            "small configuration profile {} (KELVAROQ_SMALL_PROFILE: unset or auto armed, 0 off): the streamed textures \
             go down by up to {} steps, the far bands first (the nearest band only with \
             KELVAROQ_SMALL_PROFILE_NEAR=1), while the video memory runs short{}, each step kept only if it pays \
             and given back when the room returns",
            if on { "armed" } else { "off" },
            most(),
            if card_time_on() {
                " or the card's time stays over 30 frames a second (KELVAROQ_SMALL_PROFILE_CARD_TIME=1)"
            } else {
                ""
            }
        );
        on
    })
}

static PLAYER_FULL: AtomicBool = AtomicBool::new(false);
static STEP: AtomicU8 = AtomicU8::new(0);
static STATE: Mutex<Option<Controller>> = Mutex::new(None);

pub(crate) fn player_chose(explicit_full: bool) {
    if PLAYER_FULL.swap(explicit_full, Relaxed) != explicit_full && explicit_full {
        if let Some(c) = STATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
        {
            c.clear();
        }
        if STEP.swap(0, Relaxed) != 0 {
            tracing::info!(
                "small configuration profile: the player chose full texture detail, its levels given back"
            );
        }
    }
}

pub fn step() -> u8 {
    if PLAYER_FULL.load(Relaxed) {
        0
    } else {
        STEP.load(Relaxed)
    }
}

pub(crate) fn second(s: &Sample) {
    if !armed() || PLAYER_FULL.load(Relaxed) {
        return;
    }
    let mut state = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let c = state.get_or_insert_with(|| Controller::with(card_time_on(), most()));
    let decision = c.second(s);
    let step = c.step();
    STEP.store(step, Relaxed);
    let busy = c
        .busy_mean()
        .map_or_else(|| "not measured".to_owned(), |b| format!("{b:.1} ms"));
    match decision {
        Move::Stay => {}
        Move::Up(cause) => tracing::info!(
            step,
            "small configuration profile: streamed textures at step {step} of {} for the {}: {} MB in use for a \
             target of {} MB, {} MB moved out lately, card busy {busy} a frame",
            most(),
            cause.name(),
            s.used >> 20,
            s.target >> 20,
            s.moved >> 20
        ),
        Move::Down => tracing::info!(
            step,
            "small configuration profile: a step given back, the room is there again: {} MB in use for a target of {} \
             MB, card busy {busy} a frame",
            s.used >> 20,
            s.target >> 20
        ),
        Move::Revert => tracing::info!(
            step,
            "small configuration profile: the step taken for the card's time saved under {MIN_GAIN_MS} ms, given back \
             and not tried again for {BLOCK_S} s (card busy {busy} a frame)"
        ),
    }
}
