// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::time::Duration;

pub(crate) const FOUNDED_AFTER_S: f64 = 30.0;
pub(crate) const OTHER_SAMPLES: usize = 16;
pub(crate) const SLOW_SAMPLES: usize = 3;
pub(crate) const KEPT: usize = 255;
pub(crate) const FAST_PRIOR_MS: f64 = 100.0;
pub(crate) const PRIOR_SHARE: f64 = 0.25;
const RATIO_BOUNDS: (f64, f64) = (0.01, 50.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub(crate) costed_ms: u64,
    pub(crate) costed: usize,
    pub(crate) others: usize,
}

impl Work {
    pub(crate) fn add(&mut self, cost_ms: u32) {
        if cost_ms > 0 {
            self.costed_ms += u64::from(cost_ms);
            self.costed += 1;
        } else {
            self.others += 1;
        }
    }

    pub(crate) fn remove(&mut self, cost_ms: u32) {
        if cost_ms > 0 {
            self.costed_ms = self.costed_ms.saturating_sub(u64::from(cost_ms));
            self.costed = self.costed.saturating_sub(1);
        } else {
            self.others = self.others.saturating_sub(1);
        }
    }

    fn is_empty(self) -> bool {
        self.costed == 0 && self.others == 0
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TimeLeft {
    noted_ms: u64,
    took_ms: u64,
    costed: usize,
    others: VecDeque<u32>,
}

impl TimeLeft {
    pub(crate) const fn new() -> TimeLeft {
        TimeLeft { noted_ms: 0, took_ms: 0, costed: 0, others: VecDeque::new() }
    }

    pub(crate) fn made(&mut self, cost_ms: u32, took_ms: u64) {
        if cost_ms > 0 {
            self.noted_ms += u64::from(cost_ms);
            self.took_ms += took_ms;
            self.costed += 1;
        } else {
            if self.others.len() == KEPT {
                self.others.pop_front();
            }
            self.others.push_back(u32::try_from(took_ms).unwrap_or(u32::MAX));
        }
    }

    pub(crate) fn ratio(&self) -> Option<f64> {
        (self.costed >= SLOW_SAMPLES && self.noted_ms > 0)
            .then(|| (self.took_ms as f64 / self.noted_ms as f64).clamp(RATIO_BOUNDS.0, RATIO_BOUNDS.1))
    }

    pub(crate) fn median(&self) -> Option<f64> {
        if self.others.len() < OTHER_SAMPLES {
            return None;
        }
        let mut sorted: Vec<u32> = self.others.iter().copied().collect();
        sorted.sort_unstable();
        let n = sorted.len();
        Some(if n.is_multiple_of(2) { (f64::from(sorted[n / 2 - 1]) + f64::from(sorted[n / 2])) / 2.0 } else { f64::from(sorted[n / 2]) })
    }

    pub(crate) fn left(&self, elapsed_s: f64, work: Work, workers: usize) -> Option<Duration> {
        if work.is_empty() {
            return Some(Duration::ZERO);
        }
        if elapsed_s < FOUNDED_AFTER_S {
            return None;
        }
        let ratio = self.ratio();
        let costed = if work.costed > 0 { ratio? * work.costed_ms as f64 } else { 0.0 };
        let others = match (work.others, self.median()) {
            (0, _) => 0.0,
            (n, Some(median)) => n as f64 * median,
            (n, None) => {
                let priced = n as f64 * FAST_PRIOR_MS * ratio?;
                if priced > PRIOR_SHARE * (costed + priced) {
                    return None;
                }
                priced
            }
        };
        Some(Duration::from_secs_f64((costed + others) / 1000.0 / workers.max(1) as f64))
    }
}
