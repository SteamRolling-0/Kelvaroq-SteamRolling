// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;

pub(crate) const HISTORY: usize = 8192;

const WINDOW_MS: f32 = 10_000.0;
const WINDOW_FRAMES: usize = 1_000;
pub(crate) const TARGETS: [u32; 2] = [30, 60];

pub(crate) fn in_simple_view() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var_os("KELVAROQ_PANEL_ONE_LOW").is_none_or(|v| v != "0")
    });
    *ON
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Summary {
    pub frames: u32,
    pub seconds: f32,
    pub average_fps: f32,
    pub low1: Option<f32>,
    pub low01: Option<f32>,
    pub min_ms: f32,
    pub max_ms: f32,
    pub median_ms: f32,
    pub hitches: u32,
    pub held: [f32; 2],
}

fn slowest(n: usize, per_mille: usize) -> usize {
    (n * per_mille).div_ceil(1_000)
}

fn low(frames: &mut [f32], k: usize) -> f32 {
    let k = k.clamp(1, frames.len());
    if k < frames.len() {
        frames.select_nth_unstable_by(k - 1, |a, b| b.total_cmp(a));
    }
    let time: f64 = frames[..k].iter().map(|&ms| f64::from(ms)).sum();
    (k as f64 * 1000.0 / time.max(1e-9)) as f32
}

pub(crate) fn window(times: &VecDeque<f32>, window: &mut Vec<f32>) {
    window.clear();
    let mut total = 0.0f64;
    for &ms in times.iter().rev() {
        if total >= f64::from(WINDOW_MS) && window.len() >= WINDOW_FRAMES {
            break;
        }
        if !(ms.is_finite() && ms >= 0.0) {
            continue;
        }
        window.push(ms);
        total += f64::from(ms);
    }
}

pub(crate) fn summary(window: &mut [f32], nearest_rank: bool) -> Option<Summary> {
    let n = window.len();
    let total: f64 = window.iter().map(|&ms| f64::from(ms)).sum();
    if n < 2 || total <= 0.0 {
        return None;
    }
    let (min_ms, max_ms) = window.iter().fold((f32::MAX, 0.0f32), |(lo, hi), &ms| (lo.min(ms), hi.max(ms)));
    let held = TARGETS.map(|fps| {
        let period = 1000.0 / f64::from(fps);
        window.iter().filter(|&&ms| f64::from(ms) <= period).count() as f32 / n as f32
    });
    let average_fps = (n as f64 * 1000.0 / total) as f32;
    let k1 = slowest(n, 10);
    let k01 = slowest(n, 1);
    let low1 = low(window, k1);
    let low01 = low(&mut window[..k1], k01);
    let mid = if nearest_rank { (n - 1) / 2 } else { n / 2 };
    window.select_nth_unstable_by(mid, f32::total_cmp);
    let median_ms = window[mid];
    let hitches = window.iter().filter(|&&ms| ms > 2.0 * median_ms).count() as u32;
    Some(Summary {
        frames: n as u32,
        seconds: (total / 1000.0) as f32,
        average_fps,
        low1: (n >= 100).then_some(low1),
        low01: (n >= 1_000).then_some(low01),
        min_ms,
        max_ms,
        median_ms,
        hitches,
        held,
    })
}
