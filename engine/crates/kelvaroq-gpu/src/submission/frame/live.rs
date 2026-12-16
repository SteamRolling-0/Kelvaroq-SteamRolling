// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::time::Duration;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_F10_RATE_LIVE").ok().is_none_or(|v| v.trim() != "0");
        tracing::info!(on, "frame interval: a rate given by the settings menu runs at once (KELVAROQ_F10_RATE_LIVE, =0 off)");
        on
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Live {
    pub(super) interval: Duration,
    pub(super) until: u64,
}

pub(super) const WINDOW_FRAMES: u64 = 8;

pub(super) fn interval_of(fps: u32) -> Option<Duration> {
    (fps > 0 && fps < 1000)
        .then(|| Duration::from_micros((1_000_000 + u64::from(fps) / 2) / u64::from(fps)))
}

pub(super) fn answered(asked: Duration, live: Option<Live>, frame: u64) -> (Duration, bool) {
    match live {
        Some(l) if frame <= l.until => {
            if asked.abs_diff(l.interval) <= Duration::from_micros(2) {
                (asked, false)
            } else {
                (l.interval, true)
            }
        }
        _ => (asked, false),
    }
}
