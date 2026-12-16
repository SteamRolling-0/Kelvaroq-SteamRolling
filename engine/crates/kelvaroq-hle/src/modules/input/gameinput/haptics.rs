// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(not(windows), allow(dead_code))]

pub mod wave;

#[cfg(windows)]
mod endpoint;
#[cfg(windows)]
mod player;

#[cfg(windows)]
pub(super) use player::Player;

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::dualsense::{Haptics, Sony};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Off,
    Emulation,
    Audio,
}

impl Switch {
    pub fn of(value: Option<&str>) -> Switch {
        match value.map(str::trim) {
            Some(v) if v == "0" || v.eq_ignore_ascii_case("off") => Switch::Off,
            Some(v) if v.eq_ignore_ascii_case("hid") => Switch::Emulation,
            _ => Switch::Audio,
        }
    }
}

pub fn switch() -> Switch {
    static SWITCH: LazyLock<Switch> = LazyLock::new(|| {
        let switch = Switch::of(std::env::var("KELVAROQ_DUALSENSE_HAPTICS").ok().as_deref());
        tracing::info!(?switch, "DualSense vibration (KELVAROQ_DUALSENSE_HAPTICS)");
        switch
    });
    *SWITCH
}

pub const STALL: Duration = Duration::from_millis(250);

static TARGET: AtomicU64 = AtomicU64::new(0);
static LEVELS: AtomicU32 = AtomicU32::new(0);
static FED_AT: AtomicU64 = AtomicU64::new(0);
static SILENT: AtomicBool = AtomicBool::new(false);

fn epoch() -> Instant {
    static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
    *EPOCH
}

fn now_ms() -> u64 {
    epoch().elapsed().as_millis() as u64 + 1
}

pub fn live(fed: u64, now: u64) -> bool {
    fed != 0 && now.saturating_sub(fed) < STALL.as_millis() as u64
}

pub fn audio_for(id: u64) -> bool {
    TARGET.load(Ordering::Acquire) == id + 1 && live(FED_AT.load(Ordering::Acquire), now_ms())
}

pub fn levels() -> [f32; 2] {
    if SILENT.load(Ordering::Acquire) || TARGET.load(Ordering::Acquire) == 0 {
        return [0.0; 2];
    }
    let both = LEVELS.load(Ordering::Acquire);
    [
        (both >> 16) as f32 / 65535.0,
        (both & 0xFFFF) as f32 / 65535.0,
    ]
}

fn fed() {
    FED_AT.store(now_ms(), Ordering::Release);
}

fn aim(id: Option<u64>) {
    LEVELS.store(0, Ordering::Release);
    FED_AT.store(0, Ordering::Release);
    TARGET.store(id.map_or(0, |id| id + 1), Ordering::Release);
}

pub fn gone(id: u64) {
    if TARGET
        .compare_exchange(id + 1, 0, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        LEVELS.store(0, Ordering::Release);
    }
}

pub fn silence() {
    SILENT.store(true, Ordering::Release);
    LEVELS.store(0, Ordering::Release);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub on: bool,
    pub percent: u8,
}

pub fn share(level: u16, percent: u8) -> u16 {
    (u32::from(level) * u32::from(percent.min(100)) / 100) as u16
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub kind: Sony,
    pub emulation: Haptics,
    pub motors: (u16, u16),
    pub releasing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audio {
    pub aimed: bool,
    pub playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub haptics: Haptics,
    pub motors: (u8, u8),
    pub audio: Option<(u16, u16)>,
}

pub fn plan(asked: Asked, switch: Switch, choice: Choice, audio: Audio) -> Plan {
    let bytes = |(low, high): (u16, u16)| ((low >> 8) as u8, (high >> 8) as u8);
    if asked.kind != Sony::DualSense || switch == Switch::Off {
        let motors = if asked.releasing {
            (0, 0)
        } else {
            bytes(asked.motors)
        };
        return Plan {
            haptics: Haptics::Classic,
            motors,
            audio: None,
        };
    }
    let fallback = if choice.on {
        asked.emulation
    } else {
        Haptics::Classic
    };
    if asked.releasing {
        return Plan {
            haptics: fallback,
            motors: (0, 0),
            audio: audio.aimed.then_some((0, 0)),
        };
    }
    let shared = (
        share(asked.motors.0, choice.percent),
        share(asked.motors.1, choice.percent),
    );
    let levels = (audio.aimed && choice.on && switch == Switch::Audio).then_some(shared);
    if levels.is_some() && audio.playing {
        return Plan {
            haptics: Haptics::Audio,
            motors: (0, 0),
            audio: levels,
        };
    }
    Plan {
        haptics: fallback,
        motors: bytes(shared),
        audio: levels,
    }
}

pub fn plan_for(id: u64, asked: Asked, choice: Choice) -> Plan {
    let aimed = TARGET.load(Ordering::Acquire) == id + 1;
    let plan = plan(
        asked,
        switch(),
        choice,
        Audio {
            aimed,
            playing: audio_for(id),
        },
    );
    if let Some((heavy, light)) = plan.audio
        && aimed
    {
        LEVELS.store(u32::from(heavy) << 16 | u32::from(light), Ordering::Release);
    }
    plan
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Switch,
    Player,
    NoPad,
    Pads,
    NotSeated,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Switch => "KELVAROQ_DUALSENSE_HAPTICS keeps the pad's emulation",
            Why::Player => "the player turned the native vibration off",
            Why::NoPad => "no DualSense on USB",
            Why::Pads => "more than one DualSense on USB: the pad's emulation plays for each",
            Why::NotSeated => "the DualSense on USB is not in a slot the title reads",
        }
    }
}

pub fn audio_pad(switch: Switch, choice: Choice, usb: &[(u64, bool)]) -> Result<u64, Why> {
    if usb.is_empty() {
        return Err(Why::NoPad);
    }
    if switch != Switch::Audio {
        return Err(Why::Switch);
    }
    if !choice.on {
        return Err(Why::Player);
    }
    match usb {
        [(id, true)] => Ok(*id),
        [_] => Err(Why::NotSeated),
        _ => Err(Why::Pads),
    }
}

pub fn named_dualsense(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.contains("dualsense") || name.contains("wireless controller")
}

pub fn pick(devices: &[(u32, String, i32)]) -> Option<u32> {
    let mut found = devices
        .iter()
        .filter(|(_, name, channels)| *channels == 4 && named_dualsense(name));
    match (found.next(), found.next()) {
        (Some((id, ..)), None) => Some(*id),
        _ => None,
    }
}

pub const QUIET: f32 = 0.01;

pub fn heard(muted: bool, master: f32, actuators: [f32; 2]) -> bool {
    !muted && master * actuators[0].max(actuators[1]) >= QUIET
}
