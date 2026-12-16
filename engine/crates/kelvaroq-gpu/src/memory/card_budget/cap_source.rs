// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;

mod host_memory;

pub(super) const STEP_MB: u64 = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Dxgi,
    Launcher,
    Margin,
    Physical,
}

impl Source {
    pub(super) fn word(self) -> &'static str {
        match self {
            Source::Dxgi => "dxgi",
            Source::Launcher => "launcher",
            Source::Margin => "margin",
            Source::Physical => "physical",
        }
    }
}

pub(super) fn source_of(system: u64, asked: u64, margined: u64, bounded: u64) -> Source {
    if bounded < margined {
        Source::Physical
    } else if margined < asked {
        Source::Margin
    } else if asked < system {
        Source::Launcher
    } else {
        Source::Dxgi
    }
}

pub(super) fn due(said: Option<(Source, u64)>, now: (Source, u64)) -> bool {
    said.is_none_or(|(source, mb)| source != now.0 || mb.abs_diff(now.1) >= STEP_MB)
}

static SAID: Mutex<Option<(Source, u64)>> = Mutex::new(None);

pub(super) fn say(source: Source, budget: u64) {
    let now = (source, budget >> 20);
    let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if due(*said, now) {
        *said = Some(now);
        let details = if *super::pressure::WARN_BY_SOURCE {
            host_memory::details()
        } else {
            String::new()
        };
        tracing::info!(
            "card memory: cap source {}, budget {} MB{details}",
            source.word(),
            now.1
        );
    }
}
