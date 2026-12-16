// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const DEFAULT_MS: u32 = 100;
pub const MOST_MS: u32 = 250;

pub fn lead_ms_of(value: Option<&str>) -> u32 {
    value
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_MS)
        .min(MOST_MS)
}

pub fn frames(lead_ms: u32, rate: u32, samples_per_frame: usize) -> usize {
    if samples_per_frame == 0 {
        return 0;
    }
    let samples = u64::from(lead_ms) * u64::from(rate);
    (samples.div_ceil(1000) as usize).div_ceil(samples_per_frame)
}
