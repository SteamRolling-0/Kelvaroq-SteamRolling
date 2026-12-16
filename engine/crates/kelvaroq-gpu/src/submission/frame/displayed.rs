// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Pacer, clock_cap, lock_pacer};
use crate::presentation::framegen::{automatic, dlssfg};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

pub fn forced() -> Option<bool> {
    static FORCED: LazyLock<Option<bool>> =
        LazyLock::new(|| forced_of(std::env::var("KELVAROQ_FPS_CAP_DISPLAYED").ok().as_deref()));
    *FORCED
}

fn forced_of(value: Option<&str>) -> Option<bool> {
    value.map(|v| v.trim() != "0")
}

pub fn choice_offered() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| {
        std::env::var("KELVAROQ_FPS_CAP_CHOICE")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    });
    *ON
}

static SETTING: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    enabled_with(forced(), choice_offered(), SETTING.load(Relaxed))
}

fn enabled_with(forced: Option<bool>, offered: bool, setting: bool) -> bool {
    forced.unwrap_or(!offered || setting)
}

pub fn setting() -> bool {
    SETTING.load(Relaxed)
}

pub fn set_setting(displayed: bool) {
    if SETTING.swap(displayed, Relaxed) == displayed {
        return;
    }
    tracing::info!(
        displayed,
        in_force = enabled(),
        "frame limit: the player's choice of the frames it counts"
    );
    super::reselect();
}

pub fn pictures_now() -> u32 {
    if automatic::holding() {
        1
    } else {
        1 + dlssfg::pacing_extras()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Limit(u32);

impl Limit {
    fn interval(self, generated: u32, suspended: bool) -> Duration {
        let pictures = if suspended {
            1
        } else {
            1 + u64::from(generated)
        };
        Duration::from_nanos((pictures * 1_000_000_000).div_ceil(u64::from(self.0)))
    }

    pub(crate) fn step(self, measured: Duration) -> Duration {
        measured.max(self.interval(0, false))
    }

    pub(crate) fn refresh(self, hz: u32) -> u32 {
        hz.min(self.0)
    }
}

pub(crate) fn displayed_cap() -> Option<Limit> {
    lock_pacer().displayed
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Asked {
    rate: Option<f64>,
    forced: bool,
    hold: bool,
}

impl Pacer {
    pub(super) fn select_rate(
        &mut self,
        rate: Option<f64>,
        forced: bool,
        hold: bool,
        enabled: bool,
    ) {
        self.asked = Some(Asked { rate, forced, hold });
        self.displayed = match rate {
            Some(fps @ (20.0 | 30.0 | 40.0 | 60.0 | 120.0))
                if enabled && !forced && (fps != 40.0 || hold) =>
            {
                Some(Limit(fps as u32))
            }
            _ => None,
        };
        if self.displayed.is_some() {
            self.refresh_generation();
        } else {
            self.change_cap(clock_cap(rate, forced, hold));
        }
    }

    pub(super) fn reselect(&mut self, enabled: bool) {
        if let Some(Asked { rate, forced, hold }) = self.asked {
            self.select_rate(rate, forced, hold, enabled);
        }
    }

    pub(super) fn refresh_generation(&mut self) {
        if self.displayed.is_some() {
            self.series(dlssfg::pacing_extras(), automatic::holding());
        }
    }

    fn series(&mut self, generated: u32, suspended: bool) {
        if let Some(limit) = self.displayed {
            self.change_cap(Some(limit.interval(generated, suspended)));
        }
    }

    pub(super) fn change_cap(&mut self, cap: Option<Duration>) {
        if self.cap != cap {
            self.cap = cap;
            self.rebase_ticks();
        }
    }
}
