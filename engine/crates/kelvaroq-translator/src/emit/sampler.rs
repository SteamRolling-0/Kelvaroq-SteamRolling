// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticSampler {
    pub filter: u32,
    pub address: [u32; 3],
    pub mip_lod_bias: f32,
    pub max_anisotropy: u32,
    pub comparison: u32,
    pub border: u32,
    pub min_lod: f32,
    pub max_lod: f32,
}

impl Eq for StaticSampler {}

pub(crate) fn point_round() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_POINT_ROUND.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_POINT_ROUND").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_POINT_ROUND: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn rounds_point(w: [u32; 4]) -> bool {
    w[2] >> 20 & 0xF == 0 && w[0] >> 27 & 1 == 0 && w[0] >> 15 & 1 == 0
}

pub(crate) const HALF_STEP: f32 = 1.0 / 512.0;

const ADDRESS_MODES: [u32; 8] = [
    1,
    2,
    3,
    5,
    3,
    5,
    4,
    5,
];

const FILTER_ANISOTROPIC: u32 = 0x55;

impl StaticSampler {
    pub fn from_words(w: [u32; 4]) -> Self {
        let bits = |word: usize, first: u32, count: u32| (w[word] >> first) & ((1 << count) - 1);
        let address = [0, 3, 6].map(|first| ADDRESS_MODES[bits(0, first, 3) as usize]);
        let (mag, min, mip) = (bits(2, 20, 2), bits(2, 22, 2), bits(2, 26, 2));
        let reduction = match bits(0, 29, 2) {
            1 => 2,
            2 => 3,
            _ => 0,
        };
        let shape = if mag >= 2 || min >= 2 {
            FILTER_ANISOTROPIC
        } else {
            ((min & 1) << 4) | ((mag & 1) << 2) | u32::from(mip == 2)
        };
        let fixed = |raw: u32| raw as f32 / 256.0;
        let bias = bits(2, 0, 14) as i32;
        let bias = (bias - ((bias & 0x2000) << 1)) as f32 / 256.0;
        let (min_lod, max_lod) = match mip {
            0 => (0.0, 0.0),
            _ => (fixed(bits(1, 0, 12)), fixed(bits(1, 12, 12))),
        };
        StaticSampler {
            filter: shape | (reduction << 7),
            address,
            mip_lod_bias: bias,
            max_anisotropy: 1 << bits(0, 9, 3).min(4),
            comparison: bits(0, 12, 3) + 1,
            border: bits(3, 30, 2) % 3,
            min_lod,
            max_lod,
        }
    }
}

#[cfg(test)]
mod contract_tests;
