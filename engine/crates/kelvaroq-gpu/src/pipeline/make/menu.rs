// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};

static EARLY: AtomicBool = AtomicBool::new(false);

pub fn phase_wait_ready() {
    if std::env::var_os("KELVAROQ_START_MENU_INPUT").is_none_or(|v| v != "0") {
        EARLY.store(true, Ordering::Release);
    }
}

fn hold(active: bool, guarded: bool, listed: bool, covered: bool) -> bool {
    active && (!guarded || !listed || covered)
}

pub(super) fn blocked(covered: bool) -> bool {
    hold(
        super::HOLD.load(Ordering::Relaxed),
        EARLY.load(Ordering::Acquire),
        super::LISTED_QUEUED.load(Ordering::Acquire) && super::LISTING.get().is_some(),
        covered,
    )
}

pub fn hold_menu_devices() -> bool {
    blocked(crate::presentation::splash::is_holding())
}
