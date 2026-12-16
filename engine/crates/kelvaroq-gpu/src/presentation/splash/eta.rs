// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

#[derive(Default)]
pub struct Eta {
    total: u64,
    rose: Option<f64>,
    from: Option<(f64, u64)>,
    last: Option<(f64, u64)>,
    rate: Option<f64>,
    shown: Option<(f64, Duration)>,
}

impl Eta {
    pub const QUIET: f64 = 3.0;
    pub const FIRST: f64 = 2.0;
    pub const WINDOW: f64 = 30.0;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn sample(&mut self, t: f64, done: u64, total: u64) -> Option<Duration> {
        if self.last.is_some_and(|(_, d)| done < d) {
            *self = Eta::default();
        }
        if self.rose.is_none() || total > self.total {
            self.total = total;
            self.rose = Some(t);
            self.from = None;
            self.rate = None;
            self.shown = None;
        }
        if total == 0 || done >= total {
            self.last = Some((t, done));
            self.shown = None;
            return None;
        }
        if t - self.rose.unwrap_or(t) < Self::QUIET {
            self.last = Some((t, done));
            return None;
        }
        let (t0, _) = *self.from.get_or_insert((t, done));
        match self.last {
            Some((tl, dl)) if t - tl >= 0.25 => {
                if tl >= t0 {
                    let dt = t - tl;
                    let r = done.saturating_sub(dl) as f64 / dt;
                    let span = t - t0;
                    let k = if span <= Self::WINDOW { dt / span } else { 1.0 - (-dt / Self::WINDOW).exp() };
                    self.rate = Some(self.rate.map_or(r, |old| old + (r - old) * k));
                }
                self.last = Some((t, done));
            }
            Some(_) => {}
            None => self.last = Some((t, done)),
        }
        let rate = self.rate.filter(|r| *r > 0.0 && t - t0 >= Self::FIRST)?;
        let left = Duration::from_secs_f64(((total - done) as f64 / rate).max(1.0));
        match self.shown {
            Some((at, d)) if t - at < 1.0 => Some(d),
            _ => {
                self.shown = Some((t, left));
                Some(left)
            }
        }
    }

    pub fn estimating(&self) -> bool {
        self.last.is_some() && self.shown.is_none()
    }
}
