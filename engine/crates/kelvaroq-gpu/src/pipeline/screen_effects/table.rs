// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Effect;

#[derive(Clone, Copy)]
pub(super) struct Site {
    pub at: usize,
    pub console: u32,
    pub edited: u32,
}

pub(super) const fn guard(at: usize, console: u32) -> Site {
    Site {
        at,
        console,
        edited: 0xbf06_8080,
    }
}

pub(super) const fn focus(at: usize, console: u32) -> Site {
    Site {
        at,
        console,
        edited: (console & !0x3_ffff) | 0x80 | (0x80 << 9),
    }
}

pub(super) const fn haze(at: usize) -> Site {
    Site {
        at,
        console: 1e-5f32.to_bits(),
        edited: f32::INFINITY.to_bits(),
    }
}

pub(super) const fn channel(at: usize, console: u32, colour: u8) -> Site {
    let edited = 0x7e00_0300 | (console & 0x01fe_0000) | colour as u32;
    Site {
        at,
        console,
        edited,
    }
}

pub(super) struct Edits {
    pub effect: Effect,
    pub len: usize,
    pub fnv: u64,
    pub sites: &'static [Site],
}

pub(super) const EDITS: &[Edits] = &[
    Edits {
        effect: Effect::Vignette,
        len: 5888,
        fnv: 0x87a3_6d85_8d6f_0e95,
        sites: &[guard(0x8f0, 0xbf06_800b), guard(0x1204, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 5952,
        fnv: 0xd615_4469_48ff_59d1,
        sites: &[guard(0x938, 0xbf06_800b), guard(0x124c, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 7296,
        fnv: 0x647f_88fb_e0eb_82e7,
        sites: &[guard(0x93c, 0xbf06_800b), guard(0x127c, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 7360,
        fnv: 0x832f_8a4f_aac4_f4bf,
        sites: &[guard(0x984, 0xbf06_800b), guard(0x12c4, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 5888,
        fnv: 0x92cc_9787_45d9_ff21,
        sites: &[guard(0x900, 0xbf06_800b), guard(0x120c, 0xbf06_802b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 5952,
        fnv: 0x5d31_187e_e21e_0397,
        sites: &[guard(0x950, 0xbf06_800b), guard(0x1264, 0xbf06_802b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 7360,
        fnv: 0x33ee_0c14_5610_ff30,
        sites: &[guard(0x970, 0xbf06_800b), guard(0x12b4, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 7424,
        fnv: 0xdb43_9906_ab2e_fc9e,
        sites: &[guard(0x9c0, 0xbf06_800b), guard(0x1304, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 8768,
        fnv: 0x4948_6e8e_ead0_229b,
        sites: &[guard(0x93c, 0xbf06_800b), guard(0x1854, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 8832,
        fnv: 0x4d6c_466f_1806_0f0a,
        sites: &[guard(0x984, 0xbf06_800b), guard(0x189c, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 8832,
        fnv: 0x39bc_c800_033a_8770,
        sites: &[guard(0x970, 0xbf06_800b), guard(0x188c, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 8896,
        fnv: 0x6946_e105_aa2f_10b3,
        sites: &[guard(0x9c0, 0xbf06_800b), guard(0x18dc, 0xbf06_801b)],
    },
    Edits {
        effect: Effect::Vignette,
        len: 1920,
        fnv: 0x4944_f6f2_af4f_0c8e,
        sites: &[guard(0x80, 0xbf06_8017)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 1920,
        fnv: 0x6271_9571_cce2_0a3d,
        sites: &[focus(0x324, 0x03fc_3706), focus(0x524, 0x03fc_0106)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 1920,
        fnv: 0xe78d_36f3_6163_d2c2,
        sites: &[focus(0x324, 0x03fc_3706), focus(0x524, 0x03fc_0106)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 1920,
        fnv: 0x1be1_db24_ca52_8265,
        sites: &[focus(0x35c, 0x03fc_0b09), focus(0x41c, 0x03fc_2108)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 3968,
        fnv: 0xfd7c_22f9_bcf4_7182,
        sites: &[focus(0x3b4, 0x03fc_990d)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 4160,
        fnv: 0x8e9a_37d4_b4eb_e0ef,
        sites: &[focus(0x3b4, 0x03fc_990d)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 4160,
        fnv: 0xf934_e33b_137c_11cc,
        sites: &[focus(0x3bc, 0x03fc_a90d)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 4352,
        fnv: 0x08b1_f959_69ef_d6ee,
        sites: &[focus(0x3bc, 0x03fc_a90d)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 1152,
        fnv: 0x8d2b_a078_709e_197d,
        sites: &[focus(0x3a4, 0x03fc_1102)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 960,
        fnv: 0xbe47_f59f_dfad_4600,
        sites: &[focus(0x2fc, 0x03fc_1102)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 896,
        fnv: 0x90a1_779c_69f3_8800,
        sites: &[
            focus(0x23c, 0x03fd_0107),
            focus(0x268, 0x03fd_010a),
            focus(0x278, 0x03fd_0108),
            focus(0x294, 0x03fd_0109),
        ],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 1856,
        fnv: 0xf209_82a0_780d_04f9,
        sites: &[focus(0x2f4, 0x03fc_0107), focus(0x3bc, 0x03fc_0906)],
    },
    Edits {
        effect: Effect::DepthOfField,
        len: 1792,
        fnv: 0x8c74_87a9_9ca5_af8d,
        sites: &[focus(0x2dc, 0x03fc_0104), focus(0x3a4, 0x03fc_0903)],
    },
    Edits {
        effect: Effect::HeatHaze,
        len: 3520,
        fnv: 0x17d7_3901_0876_fb73,
        sites: &[haze(0x2d8)],
    },
    Edits {
        effect: Effect::HeatHaze,
        len: 3584,
        fnv: 0x5e36_9f20_2228_936c,
        sites: &[haze(0x35c)],
    },
    Edits {
        effect: Effect::HeatHaze,
        len: 2560,
        fnv: 0x8191_5c3f_105b_fb2d,
        sites: &[haze(0x520)],
    },
    Edits {
        effect: Effect::HeatHaze,
        len: 2752,
        fnv: 0x2f7e_db6a_e665_dda0,
        sites: &[haze(0x544)],
    },
    Edits {
        effect: Effect::HeatHaze,
        len: 2624,
        fnv: 0xcb91_0d18_eeae_ca44,
        sites: &[haze(0x520)],
    },
    Edits {
        effect: Effect::HeatHaze,
        len: 2816,
        fnv: 0x110b_5f53_7000_681d,
        sites: &[haze(0x544)],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 2816,
        fnv: 0x7ebe_ae6e_3b6b_3fc3,
        sites: &[
            channel(0x420, 0x0e1c_670d, 51),
            channel(0x428, 0x0e1e_6330, 49),
            channel(0x42c, 0x0e20_6535, 50),
            channel(0x430, 0x0e1c_5f0e, 14),
            channel(0x434, 0x0e1e_290f, 15),
            channel(0x438, 0x0e20_4510, 16),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 5888,
        fnv: 0x87a3_6d85_8d6f_0e95,
        sites: &[
            channel(0x3f0, 0x0e0c_1511, 10),
            channel(0x3f4, 0x0e14_1712, 11),
            channel(0x3f8, 0x0e0c_2906, 6),
            channel(0x3fc, 0x0e16_2b0a, 10),
            channel(0x400, 0x0e14_1913, 12),
            channel(0x404, 0x0e14_1b0a, 10),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 5952,
        fnv: 0xd615_4469_48ff_59d1,
        sites: &[
            channel(0x420, 0x0e18_1f13, 15),
            channel(0x438, 0x0e16_1d12, 14),
            channel(0x444, 0x0e0e_1b11, 13),
            channel(0x448, 0x0e14_150c, 12),
            channel(0x44c, 0x0e16_2b0b, 11),
            channel(0x450, 0x0e0e_2907, 7),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 7296,
        fnv: 0x647f_88fb_e0eb_82e7,
        sites: &[
            channel(0x3f8, 0x0e0c_1511, 10),
            channel(0x3fc, 0x0e14_1712, 11),
            channel(0x400, 0x0e0c_2906, 6),
            channel(0x404, 0x0e16_2b0a, 10),
            channel(0x408, 0x0e14_1913, 12),
            channel(0x40c, 0x0e14_1b0a, 10),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 7360,
        fnv: 0x832f_8a4f_aac4_f4bf,
        sites: &[
            channel(0x428, 0x0e18_1f13, 15),
            channel(0x440, 0x0e16_1d12, 14),
            channel(0x44c, 0x0e0c_1b11, 13),
            channel(0x450, 0x0e14_150c, 12),
            channel(0x454, 0x0e16_2b0b, 11),
            channel(0x458, 0x0e0c_2906, 6),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 5888,
        fnv: 0x92cc_9787_45d9_ff21,
        sites: &[
            channel(0x274, 0x0e0c_2106, 16),
            channel(0x284, 0x0e0c_1906, 6),
            channel(0x2fc, 0x0e18_230c, 17),
            channel(0x360, 0x0e18_210c, 12),
            channel(0x3a8, 0x0e26_2510, 18),
            channel(0x3d4, 0x0e1e_1b13, 19),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 5952,
        fnv: 0x5d31_187e_e21e_0397,
        sites: &[
            channel(0x42c, 0x0e18_270f, 19),
            channel(0x434, 0x0e1e_1110, 8),
            channel(0x43c, 0x0e1a_2912, 20),
            channel(0x44c, 0x0e18_2f0c, 12),
            channel(0x450, 0x0e10_310f, 15),
            channel(0x458, 0x0e1a_1d0d, 13),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 7360,
        fnv: 0x33ee_0c14_5610_ff30,
        sites: &[
            channel(0x2f0, 0x0e26_1913, 12),
            channel(0x304, 0x0e18_1b14, 13),
            channel(0x43c, 0x0e0c_2d13, 19),
            channel(0x440, 0x0e1a_2f0c, 12),
            channel(0x444, 0x0e18_1d15, 14),
            channel(0x448, 0x0e18_1f0c, 12),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 7424,
        fnv: 0xdb43_9906_ab2e_fc9e,
        sites: &[
            channel(0x33c, 0x0e1e_1f13, 15),
            channel(0x474, 0x0e1a_2114, 16),
            channel(0x488, 0x0e1c_2315, 17),
            channel(0x48c, 0x0e0c_2d0f, 15),
            channel(0x490, 0x0e1a_2f0d, 13),
            channel(0x494, 0x0e18_190e, 14),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 8768,
        fnv: 0x4948_6e8e_ead0_229b,
        sites: &[
            channel(0x3f8, 0x0e0c_1511, 10),
            channel(0x3fc, 0x0e14_1712, 11),
            channel(0x400, 0x0e0c_2906, 6),
            channel(0x404, 0x0e16_2b0a, 10),
            channel(0x408, 0x0e14_1913, 12),
            channel(0x40c, 0x0e14_1b0a, 10),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 8832,
        fnv: 0x4d6c_466f_1806_0f0a,
        sites: &[
            channel(0x428, 0x0e18_1f13, 15),
            channel(0x440, 0x0e16_1d12, 14),
            channel(0x44c, 0x0e0c_1b11, 13),
            channel(0x450, 0x0e14_150c, 12),
            channel(0x454, 0x0e16_2b0b, 11),
            channel(0x458, 0x0e0c_2906, 6),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 8832,
        fnv: 0x39bc_c800_033a_8770,
        sites: &[
            channel(0x2f0, 0x0e26_1913, 12),
            channel(0x304, 0x0e18_1b14, 13),
            channel(0x43c, 0x0e0c_2d13, 19),
            channel(0x440, 0x0e1a_2f0c, 12),
            channel(0x444, 0x0e18_1d15, 14),
            channel(0x448, 0x0e18_1f0c, 12),
        ],
    },
    Edits {
        effect: Effect::DarkEdges,
        len: 8896,
        fnv: 0x6946_e105_aa2f_10b3,
        sites: &[
            channel(0x33c, 0x0e1e_1f13, 15),
            channel(0x474, 0x0e1a_2114, 16),
            channel(0x488, 0x0e1c_2315, 17),
            channel(0x48c, 0x0e0c_2d0f, 15),
            channel(0x490, 0x0e1a_2f0d, 13),
            channel(0x494, 0x0e18_190e, 14),
        ],
    },
];

#[cfg(test)]
thread_local! {
    pub(super) static TEST_EDITS: std::cell::Cell<Option<&'static [Edits]>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) static TEST_EDITS_EVERYWHERE: std::sync::OnceLock<&'static [Edits]> =
    std::sync::OnceLock::new();

fn listed() -> &'static [Edits] {
    #[cfg(test)]
    if let Some(edits) = TEST_EDITS
        .get()
        .or_else(|| TEST_EDITS_EVERYWHERE.get().copied())
    {
        return edits;
    }
    EDITS
}

pub(super) fn for_code(code: &[u8]) -> impl Iterator<Item = &'static Edits> {
    let len = code.len();
    let fnv = listed()
        .iter()
        .any(|e| e.len == len)
        .then(|| kelvaroq_shader::emit::code_key(code));
    listed()
        .iter()
        .filter(move |e| e.len == len && Some(e.fnv) == fnv)
}
