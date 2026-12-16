// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const NONE: u32 = 0xffff_ffff;

pub const TRIANGLE_VERTICES: [[u32; 3]; 4] = [[0, 1, 2], [1, 3, 2], [2, 3, 4], [2, 4, 0]];

pub const BOX_SORT: u32 = 1 << 31;
pub const RETURN_BARYCENTRICS: u32 = 1 << 24;
pub const DESCRIPTOR_TYPE: u32 = 8;

pub fn vertex_map(k: u32) -> u32 {
    let v = TRIANGLE_VERTICES[(k & 3) as usize];
    v[0] | v[1] << 4 | v[2] << 8
}

pub const MISS: [f32; 4] = [f32::INFINITY, 1.0, 0.0, 0.0];
