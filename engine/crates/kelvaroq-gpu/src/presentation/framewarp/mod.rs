// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

pub(crate) mod camera;
mod edges;
mod feature;
mod frame;
pub mod input;
mod predict;
mod runtime;

pub(crate) use frame::{Shown, before_resize, record};

pub fn prepare() -> String {
    match frame::availability() {
        Ok(r) => format!(
            "Frame Warp (Reflex 2) can run: {} {} at {}, signed by NVIDIA Corporation and pinned; {}",
            runtime::FILE,
            r.version,
            r.path.display(),
            if setting() {
                "on"
            } else {
                "off until asked (frame_warp)"
            }
        ),
        Err((why, words)) => format!("Frame Warp (Reflex 2) cannot run ({}): {words}", why.word()),
    }
}

pub const REACHES: [u32; 6] = [10, 15, 19, 25, 30, 40];

pub const REACH_DEFAULT: u32 = 19;

static SETTING: AtomicBool = AtomicBool::new(false);
static REACH: AtomicU32 = AtomicU32::new(REACH_DEFAULT);
static EDGES: AtomicU8 = AtomicU8::new(Edges::Mirror as u8);

pub fn set_setting(on: bool) {
    if SETTING.swap(on, Relaxed) != on {
        tracing::info!(on, "frame warp: setting changed");
    }
}

pub fn setting() -> bool {
    imposed().on.unwrap_or_else(|| SETTING.load(Relaxed))
}

struct Imposed {
    on: Option<bool>,
    reach: Option<u32>,
    edges: Option<Edges>,
}

fn imposed() -> &'static Imposed {
    static IMPOSED: std::sync::OnceLock<Imposed> = std::sync::OnceLock::new();
    IMPOSED.get_or_init(|| {
        let var = |name: &str| {
            std::env::var(name)
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let imposed = Imposed {
            on: var("KELVAROQ_FRAME_WARP").and_then(|v| match v.as_str() {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            }),
            reach: var("KELVAROQ_FRAME_WARP_REACH")
                .and_then(|v| v.parse::<u32>().ok())
                .map(nearest_reach),
            edges: var("KELVAROQ_FRAME_WARP_EDGES").and_then(|v| Edges::of_word(&v)),
        };
        if imposed.on.is_some() || imposed.reach.is_some() || imposed.edges.is_some() {
            tracing::info!(
                on = ?imposed.on,
                reach_tenths = ?imposed.reach,
                edges = ?imposed.edges.map(Edges::word),
                "frame warp: imposed by the environment over the settings"
            );
        }
        imposed
    })
}

fn nearest_reach(tenths: u32) -> u32 {
    REACHES
        .iter()
        .copied()
        .min_by_key(|r| r.abs_diff(tenths))
        .unwrap_or(REACH_DEFAULT)
}

pub fn set_reach(tenths: u32) {
    REACH.store(nearest_reach(tenths), Relaxed);
}

pub fn reach() -> u32 {
    imposed().reach.unwrap_or_else(|| REACH.load(Relaxed))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Edges {
    #[default]
    Mirror = 0,
    Stretch = 1,
}

impl Edges {
    pub const ALL: [Edges; 2] = [Edges::Mirror, Edges::Stretch];

    pub fn word(self) -> &'static str {
        match self {
            Edges::Mirror => "mirror",
            Edges::Stretch => "stretch",
        }
    }

    pub fn of_word(word: &str) -> Option<Edges> {
        Edges::ALL
            .into_iter()
            .find(|e| e.word().eq_ignore_ascii_case(word.trim()))
    }
}

pub fn set_edges(edges: Edges) {
    EDGES.store(edges as u8, Relaxed);
}

pub fn edges() -> Edges {
    imposed().edges.unwrap_or_else(|| {
        if EDGES.load(Relaxed) == Edges::Stretch as u8 {
            Edges::Stretch
        } else {
            Edges::Mirror
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unavailable {
    NoNgx,
    NoCamera,
    NoRuntime,
    Unsigned,
    UnknownBuild,
    Refused,
}

impl Unavailable {
    pub const ALL: [Unavailable; 6] = [
        Unavailable::NoNgx,
        Unavailable::NoCamera,
        Unavailable::NoRuntime,
        Unavailable::Unsigned,
        Unavailable::UnknownBuild,
        Unavailable::Refused,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Unavailable::NoNgx => "no_ngx",
            Unavailable::NoCamera => "no_camera",
            Unavailable::NoRuntime => "no_runtime",
            Unavailable::Unsigned => "unsigned",
            Unavailable::UnknownBuild => "unknown_build",
            Unavailable::Refused => "refused",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub unavailable: Option<Unavailable>,
    pub version: Option<&'static str>,
}

pub fn report() -> Report {
    match frame::availability() {
        Ok(runtime) => Report {
            unavailable: None,
            version: Some(runtime.version),
        },
        Err((why, _)) => Report {
            unavailable: Some(why),
            version: None,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    FrameGeneration,
    Menu,
    Interface,
    Format,
}

impl Held {
    pub fn word(self) -> &'static str {
        match self {
            Held::FrameGeneration => "generation",
            Held::Menu => "menu",
            Held::Interface => "interface",
            Held::Format => "format",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Off,
    Ready,
    Warping,
    Held(Held),
    Unavailable(Unavailable),
}

impl Standing {
    pub fn word(self) -> &'static str {
        match self {
            Standing::Off => "off",
            Standing::Ready => "ready",
            Standing::Warping => "warping",
            Standing::Held(h) => h.word(),
            Standing::Unavailable(u) => u.word(),
        }
    }
}

static STANDING: AtomicU8 = AtomicU8::new(0);

fn pack(s: Standing) -> u8 {
    match s {
        Standing::Off => 0,
        Standing::Ready => 1,
        Standing::Warping => 2,
        Standing::Held(h) => 16 + h as u8,
        Standing::Unavailable(u) => 32 + u as u8,
    }
}

fn stand(s: Standing) {
    STANDING.store(pack(s), Relaxed);
}

fn unpack(v: u8) -> Standing {
    const HELD: [Held; 4] = [
        Held::FrameGeneration,
        Held::Menu,
        Held::Interface,
        Held::Format,
    ];
    const UNAVAILABLE: [Unavailable; 6] = [
        Unavailable::NoNgx,
        Unavailable::NoCamera,
        Unavailable::NoRuntime,
        Unavailable::Unsigned,
        Unavailable::UnknownBuild,
        Unavailable::Refused,
    ];
    match v {
        1 => Standing::Ready,
        2 => Standing::Warping,
        16..=31 => HELD
            .get(usize::from(v - 16))
            .map_or(Standing::Off, |h| Standing::Held(*h)),
        32..=47 => UNAVAILABLE
            .get(usize::from(v - 32))
            .map_or(Standing::Off, |u| Standing::Unavailable(*u)),
        _ => Standing::Off,
    }
}

pub fn standing() -> Standing {
    if !setting() {
        return Standing::Off;
    }
    match unpack(STANDING.load(Relaxed)) {
        Standing::Off => Standing::Ready,
        s => s,
    }
}
