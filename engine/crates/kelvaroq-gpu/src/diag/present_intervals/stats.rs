// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Figures {
    pub count: usize,
    pub mean: f64,
    pub spread: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (fraction * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

pub fn figures(intervals: &[f64]) -> Figures {
    if intervals.is_empty() {
        return Figures::default();
    }
    let count = intervals.len();
    let mean = intervals.iter().sum::<f64>() / count as f64;
    let spread = (intervals
        .iter()
        .map(|v| (v - mean) * (v - mean))
        .sum::<f64>()
        / count as f64)
        .sqrt();
    let mut sorted = intervals.to_vec();
    sorted.sort_by(f64::total_cmp);
    Figures {
        count,
        mean,
        spread,
        p50: percentile(&sorted, 0.50),
        p95: percentile(&sorted, 0.95),
        p99: percentile(&sorted, 0.99),
        max: sorted[count - 1],
    }
}

pub fn share_below(intervals: &[f64], ms: f64) -> f64 {
    if intervals.is_empty() {
        return 0.0;
    }
    intervals.iter().filter(|&&v| v < ms).count() as f64 / intervals.len() as f64
}

#[derive(Default)]
pub struct Turns {
    pub all: Vec<f64>,
    pub turns: [Vec<f64>; 2],
    presents: u64,
    pub paused: usize,
}

impl Turns {
    pub fn push(&mut self, interval: f64, longest: f64) {
        let turn = (self.presents % 2) as usize;
        self.presents += 1;
        if interval > longest {
            self.paused += 1;
            return;
        }
        self.all.push(interval);
        self.turns[turn].push(interval);
    }

    pub fn clear(&mut self) {
        self.all.clear();
        self.turns.iter_mut().for_each(Vec::clear);
        self.paused = 0;
    }
}
