// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FILTER_ANISOTROPIC, D3D12_FILTER_MIN_MAG_MIP_LINEAR, D3D12_SAMPLER_DESC,
};

pub const SWITCH: &str = "KELVAROQ_ANISOTROPY";

pub const WORDS: [&str; 5] = ["auto", "2", "4", "8", "16"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Auto,
    X2,
    X4,
    X8,
    X16,
}

impl Level {
    pub const ALL: [Level; 5] = [Level::Auto, Level::X2, Level::X4, Level::X8, Level::X16];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn word(self) -> &'static str {
        WORDS[self.index()]
    }

    pub fn of_word(word: &str) -> Option<Level> {
        Level::ALL
            .into_iter()
            .find(|l| l.word().eq_ignore_ascii_case(word.trim()))
    }

    pub fn taps(self) -> u32 {
        match self {
            Level::Auto => 0,
            Level::X2 => 2,
            Level::X4 => 4,
            Level::X8 => 8,
            Level::X16 => 16,
        }
    }

    fn of_index(i: u8) -> Level {
        Level::ALL.get(usize::from(i)).copied().unwrap_or_default()
    }
}

fn forced_of(value: Option<&str>) -> Option<Level> {
    let value = value?.trim();
    if value == "0" {
        return Some(Level::Auto);
    }
    Level::of_word(value)
}

pub fn forced() -> Option<Level> {
    static FORCED: OnceLock<Option<Level>> = OnceLock::new();
    *FORCED.get_or_init(|| {
        let value = std::env::var(SWITCH).ok().filter(|v| !v.trim().is_empty());
        let forced = forced_of(value.as_deref());
        match (&value, forced) {
            (Some(v), None) => {
                tracing::warn!("anisotropic filtering: {SWITCH}={v} is none of auto, 2, 4, 8, 16 or 0; the file's choice is used");
            }
            (_, Some(level)) => {
                tracing::info!(level = level.word(), "anisotropic filtering: fixed by {SWITCH}");
            }
            _ => {}
        }
        forced
    })
}

static SETTING: AtomicU8 = AtomicU8::new(0);

static IN_FORCE: AtomicU8 = AtomicU8::new(0);

pub fn set(level: Level) {
    let before = Level::of_index(SETTING.swap(level.index() as u8, Ordering::SeqCst));
    if before != level {
        match forced() {
            Some(fixed) => tracing::info!(
                asked = level.word(),
                kept = fixed.word(),
                "anisotropic filtering: {SWITCH} fixes the level; the file's choice waits"
            ),
            None => tracing::info!(
                level = level.word(),
                "anisotropic filtering: graphics.json's choice, from the next present"
            ),
        }
    }
}

pub fn setting() -> Level {
    Level::of_index(SETTING.load(Ordering::Relaxed))
}

pub fn wanted() -> Level {
    forced().unwrap_or_else(setting)
}

pub fn in_force() -> Level {
    Level::of_index(IN_FORCE.load(Ordering::SeqCst))
}

pub(crate) fn presented() {
    let wanted = wanted();
    if wanted == in_force() {
        return;
    }
    let before = Level::of_index(IN_FORCE.swap(wanted.index() as u8, Ordering::SeqCst));
    let remade = crate::submission::descriptor::remake_samplers();
    tracing::info!(
        from = before.word(),
        to = wanted.word(),
        remade,
        "anisotropic filtering: in force from this frame, the title's sampler slots made again"
    );
}

pub(crate) fn host_sampler(desc: D3D12_SAMPLER_DESC) -> D3D12_SAMPLER_DESC {
    force(desc, in_force())
}

pub fn force(desc: D3D12_SAMPLER_DESC, level: Level) -> D3D12_SAMPLER_DESC {
    let taps = level.taps();
    let levels = desc.MaxLOD > desc.MinLOD;
    if taps == 0 || !levels {
        return desc;
    }
    let mut out = desc;
    if desc.Filter == D3D12_FILTER_ANISOTROPIC {
        out.MaxAnisotropy = desc.MaxAnisotropy.clamp(1, 16).max(taps);
    } else if desc.Filter == D3D12_FILTER_MIN_MAG_MIP_LINEAR {
        out.Filter = D3D12_FILTER_ANISOTROPIC;
        out.MaxAnisotropy = taps;
    }
    out
}
