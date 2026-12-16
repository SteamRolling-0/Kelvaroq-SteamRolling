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

impl StaticSampler {
    pub fn from_words(w: [u32; 4]) -> Self {
        let bits = |word: u32, at: u32, n: u32| word >> at & ((1 << n) - 1);
        let address = |m: u32| [1, 2, 3, 5, 3, 5, 4, 5][m as usize];
        let (mag, min, mip) = (bits(w[2], 20, 2), bits(w[2], 22, 2), bits(w[2], 26, 2));
        let reduction = match bits(w[0], 29, 2) {
            1 => 2,
            2 => 3,
            _ => 0,
        };
        let filter = if mag >= 2 || min >= 2 {
            0x55 | reduction << 7
        } else {
            (min & 1) << 4 | (mag & 1) << 2 | u32::from(mip == 2) | reduction << 7
        };
        let lod = |v: u32| v as f32 / 256.0;
        let (min_lod, max_lod) = if mip == 0 {
            (0.0, 0.0)
        } else {
            (lod(bits(w[1], 0, 12)), lod(bits(w[1], 12, 12)))
        };
        StaticSampler {
            filter,
            address: [0, 3, 6].map(|at| address(bits(w[0], at, 3))),
            mip_lod_bias: ((bits(w[2], 0, 14) << 18) as i32 >> 18) as f32 / 256.0,
            max_anisotropy: 1 << bits(w[0], 9, 3).min(4),
            comparison: bits(w[0], 12, 3) + 1,
            border: bits(w[3], 30, 2) % 3,
            min_lod,
            max_lod,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn console_compiled_samplers_decode() {
        let point = StaticSampler::from_words([0x3088, 0x0054_0100, 0x1400_0080, 0x8000_0000]);
        assert_eq!(
            point,
            StaticSampler {
                filter: 0,
                address: [1, 2, 3],
                mip_lod_bias: 0.5,
                max_anisotropy: 1,
                comparison: 4,
                border: 2,
                min_lod: 1.0,
                max_lod: 5.25,
            }
        );
        let aniso = StaticSampler::from_words([0x369E, 0x00FF_F000, 0x18F0_3E00, 0x8000_0000]);
        assert_eq!(
            (aniso.filter, aniso.address, aniso.max_anisotropy),
            (0x55, [4, 5, 3], 8)
        );
        assert_eq!((aniso.mip_lod_bias, aniso.max_lod), (-2.0, 4095.0 / 256.0));
        let compare = StaticSampler::from_words([0x3006, 0x00FF_F000, 0x1450_0000, 0x4000_0000]);
        assert_eq!(
            (compare.filter, compare.address, compare.border),
            (0x14, [4, 1, 1], 1)
        );
        let minimum =
            StaticSampler::from_words([0x2000_3003, 0x00FF_F000, 0x1850_0000, 0x8000_0000]);
        assert_eq!((minimum.filter, minimum.address[0]), (0x115, 5));
        let mag_mip = StaticSampler::from_words([0x3002, 0, 0x1810_0000, 0x8000_0000]);
        assert_eq!((mag_mip.filter, mag_mip.max_lod), (0x05, 0.0));
        let max_aniso =
            StaticSampler::from_words([0x4000_3800, 0x00FF_F000, 0x18F0_0F00, 0x8000_0000]);
        assert_eq!(
            (
                max_aniso.filter,
                max_aniso.max_anisotropy,
                max_aniso.mip_lod_bias
            ),
            (0x1D5, 16, 15.0)
        );
    }

    #[test]
    fn the_point_samplers_that_round() {
        let point = [0x3088, 0x0054_0100, 0x1400_0080, 0x8000_0000];
        assert!(rounds_point(point));
        assert!(!rounds_point([point[0] | 1 << 27, point[1], point[2], point[3]]), "truncation bit");
        assert!(!rounds_point([point[0] | 1 << 15, point[1], point[2], point[3]]), "texel coordinates");
        for (what, w2) in [("linear mag", 1 << 20), ("linear min", 1 << 22), ("aniso", 2 << 20 | 2 << 22)] {
            assert!(!rounds_point([point[0], point[1], point[2] | w2, point[3]]), "{what}");
        }
        assert!(!rounds_point([0x369E, 0x00FF_F000, 0x18F0_3E00, 0x8000_0000]), "the console's anisotropic sampler");
        assert!(!rounds_point([0x2000_3003, 0x00FF_F000, 0x1850_0000, 0x8000_0000]), "the console's minimum sampler");
    }

    #[test]
    fn half_a_step_makes_truncation_take_the_consoles_texel() {
        let truncated = |u: f32, w: u32| (f64::from(u) * f64::from(w)).floor() as i64;
        let rounded = |u: f32, w: u32| ((f64::from(u) * f64::from(w) * 256.0).round() / 256.0).floor() as i64;
        let mut off = Vec::new();
        for w in [20u32, 24] {
            for n in 0..w {
                let u = n as f32 / w as f32;
                if truncated(u, w) != rounded(u, w) {
                    off.push((w, n));
                }
            }
        }
        assert!(!off.is_empty(), "u = n / w lands under the edge for some n (the defect)");
        for w in [1u32, 2, 3, 20, 24, 100, 256, 1000, 2048, 4096] {
            let wf = w as f32;
            for n in 0..w {
                let u = n as f32 / wf;
                let moved = u + HALF_STEP / wf;
                assert_eq!(truncated(moved, w), rounded(u, w), "size {w}, texel {n}");
                assert_eq!(truncated(moved, w), i64::from(n), "size {w}, texel {n}");
                let under = (n as f32 + 1.0 - 1.0 / 128.0) / wf;
                assert_eq!(truncated(under + HALF_STEP / wf, w), i64::from(n), "size {w}, texel {n}: two steps under the next edge");
            }
        }
    }
}
