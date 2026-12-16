// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;

const STEP_US: u32 = 10;
const HISTOGRAM_US: u32 = 100_000;
const STEPS: usize = (HISTOGRAM_US / STEP_US) as usize;
const PENDING_MOST: usize = 4096;

#[derive(Default)]
pub(crate) struct Times {
    counts: Vec<u32>,
    sums: Vec<u64>,
    long: Vec<u32>,
    frames: u64,
}

impl Times {
    pub(crate) fn add(&mut self, us: u32) {
        if self.counts.is_empty() {
            self.counts = vec![0; STEPS];
            self.sums = vec![0; STEPS];
        }
        if us >= HISTOGRAM_US {
            self.long.push(us);
        } else {
            let at = (us / STEP_US) as usize;
            self.counts[at] += 1;
            self.sums[at] += u64::from(us);
        }
        self.frames += 1;
    }

    pub(crate) fn slowest_percent_mean_us(&self) -> Option<f64> {
        if self.frames < 100 {
            return None;
        }
        let want = (self.frames as f64 / 100.0).ceil() as u64;
        let mut taken = 0u64;
        let mut sum = 0f64;
        let mut long = self.long.clone();
        long.sort_unstable_by(|a, b| b.cmp(a));
        for us in long {
            if taken == want {
                break;
            }
            taken += 1;
            sum += f64::from(us);
        }
        for at in (0..self.counts.len()).rev() {
            if taken == want {
                break;
            }
            let n = u64::from(self.counts[at]);
            if n == 0 {
                continue;
            }
            let take = n.min(want - taken);
            sum += self.sums[at] as f64 * take as f64 / n as f64;
            taken += take;
        }
        Some(sum / taken as f64)
    }
}

#[derive(Default)]
struct Segment {
    rates: Vec<f32>,
    frames: f64,
    seconds: f64,
    times: Times,
    pending: Vec<u32>,
}

static SEGMENT: Mutex<Option<Segment>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Segment) -> T) -> T {
    let mut s = SEGMENT.lock().unwrap_or_else(|e| e.into_inner());
    f(s.get_or_insert_with(Segment::default))
}

pub(crate) fn frame(us: u32) {
    with(|s| {
        if s.pending.len() < PENDING_MOST {
            s.pending.push(us);
        }
    });
}

pub(crate) fn second(fps: f64, seconds: f64, world: bool) {
    with(|s| {
        let pending = std::mem::take(&mut s.pending);
        if world {
            for us in &pending {
                s.times.add(*us);
            }
            s.rates.push(fps as f32);
            s.frames += fps * seconds;
            s.seconds += seconds;
        }
        s.pending = pending;
        s.pending.clear();
    });
}

pub fn restart() {
    *SEGMENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Segment::default());
    crate::overlay::presents::window::reset();
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub seconds: u32,
    pub median: f64,
    pub low_1pct: Option<f64>,
    pub average: f64,
}

pub fn stats() -> Option<Stats> {
    let s = SEGMENT.lock().unwrap_or_else(|e| e.into_inner());
    stats_of(s.as_ref()?)
}

fn stats_of(s: &Segment) -> Option<Stats> {
    if s.rates.is_empty() {
        return None;
    }
    let mut rates = s.rates.clone();
    rates.sort_unstable_by(f32::total_cmp);
    let n = rates.len();
    let median = if n % 2 == 1 { f64::from(rates[n / 2]) } else { (f64::from(rates[n / 2 - 1]) + f64::from(rates[n / 2])) / 2.0 };
    Some(Stats {
        seconds: n as u32,
        median,
        low_1pct: s.times.slowest_percent_mean_us().map(|us| 1e6 / us),
        average: s.frames / s.seconds.max(1e-3),
    })
}

#[cfg(test)]
pub(super) fn kept<T>(f: impl FnOnce() -> T) -> T {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let was = SEGMENT.lock().unwrap_or_else(|e| e.into_inner()).take();
    let out = f();
    *SEGMENT.lock().unwrap_or_else(|e| e.into_inner()) = was;
    out
}
