// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};

static NEXT: AtomicBool = AtomicBool::new(true);

pub(crate) fn sync_enabled() -> bool {
    std::env::var("KELVAROQ_TEARING_SYNC").as_deref() != Ok("0")
}

fn offer_tearing(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn enabled() -> bool {
    offer_tearing(std::env::var("KELVAROQ_DISPLAY_TEARING").ok().as_deref())
}

pub fn offered() -> bool {
    sync_enabled() && enabled()
}

pub fn forced() -> Option<bool> {
    override_value(std::env::var("KELVAROQ_PRESENT_TEARING").ok().as_deref())
}

fn override_value(value: Option<&str>) -> Option<bool> {
    match value {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    }
}

fn preference(forced: Option<bool>, enabled: bool, allowed: bool) -> bool {
    forced.unwrap_or(!enabled || allowed)
}

pub fn current() -> bool {
    preference(forced(), enabled(), super::config().tearing.unwrap_or(true))
}

pub fn next() -> bool {
    preference(forced(), enabled(), NEXT.load(Ordering::Relaxed))
}

pub fn set_next(allowed: bool) {
    NEXT.store(allowed, Ordering::Relaxed);
}
