// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::GuestFunction;

#[derive(Debug, Clone, Copy)]
pub struct ReflectionSites {
    pub shifts: [usize; 4],
    pub upscale: usize,
    pub update: (usize, [u8; 7]),
    pub teardown: GuestFunction,
    pub lists: [[usize; 2]; 2],
}

pub(super) const SITES: ReflectionSites = ReflectionSites {
    shifts: [0x6B4_D780, 0x6B4_D880, 0x6B4_D980, 0x6B4_DA80],
    upscale: 0x6B4_DF58,
    update: (0x15E_B674, [0x0F, 0x97, 0x05, 0xDD, 0x28, 0x56, 0x05]),
    teardown: GuestFunction {
        rva: 0x358_D170,
        entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55],
        rip_relative: &[],
    },
    lists: [[0x876_E640, 0x876_E660], [0x876_E680, 0x876_E6A0]],
};
