// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

pub(crate) const IDLE_US: u64 = 3_000_000;

pub(crate) const SLACK: u32 = 2;

pub(crate) fn autohide() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        switch_on(std::env::var_os("KELVAROQ_CURSOR_AUTOHIDE").as_deref())
    });
    *ON
}

fn switch_on(value: Option<&OsStr>) -> bool {
    !value.is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cursor {
    Menu,
    Hidden,
    Resting,
    Title,
}

pub(crate) fn client_cursor(menu: bool, blocked: bool) -> Cursor {
    if menu {
        Cursor::Menu
    } else if blocked {
        Cursor::Hidden
    } else {
        Cursor::Title
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) on: bool,
    pub(crate) client: bool,
    pub(crate) captured: bool,
    pub(crate) front: bool,
    pub(crate) pad_last: bool,
    pub(crate) still: bool,
}

pub(crate) fn shown(base: Cursor, ask: Ask, over_client: impl FnOnce() -> bool) -> Cursor {
    let rests = ask.on
        && ask.client
        && base == Cursor::Title
        && !ask.captured
        && ask.front
        && ask.pad_last
        && ask.still;
    if rests && over_client() {
        Cursor::Resting
    } else {
        base
    }
}

pub(crate) struct Rest {
    pad_us: AtomicU64,
    mouse_us: AtomicU64,
    at: Mutex<Option<[i32; 2]>>,
    found: AtomicBool,
    hidden: AtomicBool,
    before: AtomicUsize,
}

impl Rest {
    pub(crate) const fn new() -> Self {
        Rest {
            pad_us: AtomicU64::new(0),
            mouse_us: AtomicU64::new(0),
            at: Mutex::new(None),
            found: AtomicBool::new(false),
            hidden: AtomicBool::new(false),
            before: AtomicUsize::new(0),
        }
    }

    pub(crate) fn pad_pressed(&self, now_us: u64) {
        self.pad_us.store(now_us.max(1), Ordering::Relaxed);
    }

    pub(crate) fn seen(&self, at: [i32; 2], press: bool, now_us: u64) -> bool {
        let moved = {
            let mut anchor = self.at.lock().unwrap_or_else(|e| e.into_inner());
            let moved = anchor
                .is_some_and(|[x, y]| x.abs_diff(at[0]).saturating_add(y.abs_diff(at[1])) > SLACK);
            if moved || anchor.is_none() || press {
                *anchor = Some(at);
            }
            moved
        };
        let used = moved || press;
        if used {
            self.mouse_us.store(now_us.max(1), Ordering::Relaxed);
        }
        used
    }

    pub(crate) fn still(&self, now_us: u64) -> bool {
        let (pad, mouse) = (
            self.pad_us.load(Ordering::Relaxed),
            self.mouse_us.load(Ordering::Relaxed),
        );
        pad > mouse || now_us.saturating_sub(mouse) >= IDLE_US
    }

    pub(crate) fn flipped(&self, due: bool) -> bool {
        self.found.swap(due, Ordering::Relaxed) != due
    }

    pub(crate) fn hid(&self, before: usize) {
        if !self.hidden.swap(true, Ordering::Relaxed) {
            self.before.store(before, Ordering::Relaxed);
        }
    }

    pub(crate) fn ended(&self) -> Option<usize> {
        self.hidden
            .swap(false, Ordering::Relaxed)
            .then(|| self.before.swap(0, Ordering::Relaxed))
    }
}
