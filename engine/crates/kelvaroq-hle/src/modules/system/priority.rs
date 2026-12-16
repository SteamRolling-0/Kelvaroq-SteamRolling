// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass, NORMAL_PRIORITY_CLASS, SetPriorityClass,
};

pub const SWITCH: &str = "KELVAROQ_PROCESS_PRIORITY";

pub const WORDS: [&str; 2] = ["normal", "above_normal"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    #[default]
    Normal,
    AboveNormal,
}

impl Priority {
    pub const ALL: [Priority; 2] = [Priority::Normal, Priority::AboveNormal];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn word(self) -> &'static str {
        WORDS[self.index()]
    }

    pub fn of_word(word: &str) -> Option<Priority> {
        Priority::ALL.into_iter().find(|p| p.word().eq_ignore_ascii_case(word.trim()))
    }

    fn class(self) -> u32 {
        match self {
            Priority::Normal => NORMAL_PRIORITY_CLASS,
            Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        }
    }
}

fn forced_of(value: Option<&str>) -> Option<Priority> {
    value.and_then(Priority::of_word)
}

pub fn forced() -> Option<Priority> {
    static FORCED: OnceLock<Option<Priority>> = OnceLock::new();
    *FORCED.get_or_init(|| {
        let value = std::env::var(SWITCH).ok().filter(|v| !v.trim().is_empty());
        let forced = forced_of(value.as_deref());
        if let (Some(v), None) = (&value, forced) {
            tracing::warn!("process priority: {SWITCH}={v} is neither normal nor above_normal; the file's choice is used");
        }
        forced
    })
}

static SETTING: AtomicU8 = AtomicU8::new(0);

pub fn setting() -> Priority {
    match SETTING.load(Relaxed) {
        2 => Priority::AboveNormal,
        _ => Priority::Normal,
    }
}

fn wanted(forced: Option<Priority>, file: Option<Priority>) -> Option<(Priority, &'static str)> {
    match (forced, file) {
        (Some(p), _) => Some((p, SWITCH)),
        (None, Some(p)) => Some((p, "graphics.json process_priority")),
        (None, None) => None,
    }
}

pub fn start(file: Option<Priority>) {
    if let Some(p) = file {
        SETTING.store(p.index() as u8 + 1, Relaxed);
    }
    match wanted(forced(), file) {
        Some((p, by)) => {
            give(p, by);
        }
        None => tracing::info!("process priority: as Windows started the game (no process_priority in graphics.json)"),
    }
}

pub fn set(p: Priority) {
    SETTING.store(p.index() as u8 + 1, Relaxed);
    if let Some(fixed) = forced() {
        tracing::info!(asked = p.word(), kept = fixed.word(), "process priority: {SWITCH} fixes the class; the file's choice waits");
        return;
    }
    give(p, "graphics.json process_priority");
}

fn class_now() -> u32 {
    unsafe { GetPriorityClass(GetCurrentProcess()) }
}

fn give(p: Priority, by: &str) -> bool {
    if class_now() == p.class() {
        tracing::info!("process priority: {} ({by}), as it already was", p.word());
        return true;
    }
    let taken = unsafe { SetPriorityClass(GetCurrentProcess(), p.class()) } != 0;
    if taken {
        tracing::info!("process priority: {} ({by})", p.word());
    } else {
        tracing::warn!("process priority: Windows refused {} ({by}): {}", p.word(), std::io::Error::last_os_error());
    }
    taken
}
