// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

pub const APPEAR: Duration = Duration::from_millis(500);
pub const DIP: Duration = Duration::from_millis(150);
pub const LINGER: Duration = Duration::from_millis(1500);
pub const FADE_IN: Duration = Duration::from_millis(250);
pub const FADE_OUT: Duration = Duration::from_millis(400);
pub const REFRESH: Duration = Duration::from_millis(200);
pub const LONGEST_STEP: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Hidden,
    Shown,
    Leaving,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub alpha: f32,
    pub count: u64,
}

#[derive(Debug)]
pub struct Timing {
    phase: Phase,
    busy_since: Option<Instant>,
    busy_last: Option<Instant>,
    alpha: f32,
    count: u64,
    count_at: Option<Instant>,
    last: Option<Instant>,
}

impl Default for Timing {
    fn default() -> Self {
        Self::new()
    }
}

impl Timing {
    pub const fn new() -> Timing {
        Timing { phase: Phase::Hidden, busy_since: None, busy_last: None, alpha: 0.0, count: 0, count_at: None, last: None }
    }

    #[cfg(test)]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn idle(&self) -> bool {
        self.phase == Phase::Hidden && self.busy_since.is_none()
    }

    pub fn reset(&mut self) {
        *self = Timing::new();
    }

    pub fn step(&mut self, now: Instant, pending: u64, allowed: bool) -> Option<Look> {
        let dt = self.last.map_or(Duration::ZERO, |at| now.saturating_duration_since(at)).min(LONGEST_STEP);
        self.last = Some(now);
        if pending > 0 {
            self.busy_last = Some(now);
            if self.busy_since.is_none() {
                self.busy_since = Some(now);
            }
        } else if self.busy_last.is_none_or(|at| now.saturating_duration_since(at) >= DIP) {
            self.busy_since = None;
        }
        if !allowed {
            self.phase = Phase::Hidden;
            self.alpha = 0.0;
            return None;
        }
        let idle_for = self.busy_last.map_or(Duration::MAX, |at| now.saturating_duration_since(at));
        match self.phase {
            Phase::Hidden => {
                if pending > 0 && self.busy_since.is_some_and(|at| now.saturating_duration_since(at) >= APPEAR) {
                    self.phase = Phase::Shown;
                    self.count_at = None;
                }
            }
            Phase::Shown => {
                if pending == 0 && idle_for >= LINGER {
                    self.phase = Phase::Leaving;
                }
            }
            Phase::Leaving => {
                if pending > 0 {
                    self.phase = Phase::Shown;
                }
            }
        }
        match self.phase {
            Phase::Hidden => {
                self.alpha = 0.0;
                return None;
            }
            Phase::Shown => self.alpha = (self.alpha + dt.as_secs_f32() / FADE_IN.as_secs_f32()).min(1.0),
            Phase::Leaving => {
                self.alpha = (self.alpha - dt.as_secs_f32() / FADE_OUT.as_secs_f32()).max(0.0);
                if self.alpha <= 0.0 {
                    self.phase = Phase::Hidden;
                    return None;
                }
            }
        }
        let crossed = (self.count == 0) != (pending == 0);
        if crossed || self.count_at.is_none_or(|at| now.saturating_duration_since(at) >= REFRESH) {
            self.count = pending;
            self.count_at = Some(now);
        }
        Some(Look { alpha: self.alpha, count: self.count })
    }
}
