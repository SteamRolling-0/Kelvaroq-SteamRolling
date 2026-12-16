// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::hex_facts::decode_hex;

const MODE_COUNT: usize = 32;
pub(super) const ELEMENT_SIZES: usize = 5;
pub(super) const SHAPES: usize = 3;
pub(super) const INSIDE_ELEMENT: u8 = 0xF0;
const DXGI_COUNT: usize = 256;

const MAGIC: &[u8; 8] = b"KVTXTBL1";
const MODES_AT: usize = MAGIC.len();
const MICRO_BITS_AT: usize = MODES_AT + 4 * MODE_COUNT;
const MICRO_2D_AT: usize = MICRO_BITS_AT + 8 * SHAPES * ELEMENT_SIZES;
const MICRO_3D_AT: usize = MICRO_2D_AT + 2 * ELEMENT_SIZES;
const THICK_BASE_AT: usize = MICRO_3D_AT + 3 * ELEMENT_SIZES;
const DXGI_AT: usize = THICK_BASE_AT + 3 * ELEMENT_SIZES;

const FILE: [u8; DXGI_AT + DXGI_COUNT] = decode_hex(include_str!("../texture-tables.hex"));

const _: () = {
    let mut k = 0;
    while k < MAGIC.len() {
        assert!(FILE[k] == MAGIC[k], "texture-tables.hex: not a texture table file");
        k += 1;
    }
    let mut mode = 0;
    while mode < MODE_COUNT {
        let size = FILE[MODES_AT + 4 * mode];
        assert!(size == 255 || size & 1 == 0, "texture-tables.hex: an odd block size");
        mode += 1;
    }
    let mut table = 0;
    while table < SHAPES * ELEMENT_SIZES {
        let e = table % ELEMENT_SIZES;
        let mut bit = 0;
        while bit < 8 {
            let v = FILE[MICRO_BITS_AT + 8 * table + bit];
            assert!((v == INSIDE_ELEMENT) == (bit < e), "texture-tables.hex: element bytes out of place");
            assert!(v == INSIDE_ELEMENT || ((v >> 4) < 3 && (v & 15) < 8), "texture-tables.hex: a bad axis bit");
            bit += 1;
        }
        table += 1;
    }
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MicroTile {
    Standard,
    Display,
    Rotated,
    Depth,
    Plain,
}

fn mode_field(mode: u32, field: usize) -> Option<u8> {
    let mode = mode as usize;
    (mode < MODE_COUNT).then(|| FILE[MODES_AT + 4 * mode + field])
}

pub(super) fn block_size_log2(mode: u32) -> Option<u32> {
    mode_field(mode, 0).filter(|&v| v != 255).map(u32::from)
}

pub(super) fn micro_tile(mode: u32) -> MicroTile {
    match mode_field(mode, 1) {
        Some(0) => MicroTile::Standard,
        Some(1) => MicroTile::Display,
        Some(2) => MicroTile::Rotated,
        Some(3) => MicroTile::Depth,
        _ => MicroTile::Plain,
    }
}

pub(super) fn allowed_in_volume(mode: u32) -> bool {
    mode_field(mode, 3) == Some(1)
}

pub(super) const fn micro_bits(shape: usize, e: usize) -> [u8; 8] {
    let at = MICRO_BITS_AT + 8 * (shape * ELEMENT_SIZES + e);
    let mut bits = [0; 8];
    let mut k = 0;
    while k < 8 {
        bits[k] = FILE[at + k];
        k += 1;
    }
    bits
}

pub(super) fn micro_2d(e: u32) -> [u32; 2] {
    let at = MICRO_2D_AT + 2 * e as usize;
    [u32::from(FILE[at]), u32::from(FILE[at + 1])]
}

pub(super) fn micro_3d(e: u32) -> [u32; 3] {
    three(MICRO_3D_AT + 3 * e as usize)
}

pub(super) fn thick_base(e: u32) -> [u32; 3] {
    three(THICK_BASE_AT + 3 * e as usize)
}

fn three(at: usize) -> [u32; 3] {
    [u32::from(FILE[at]), u32::from(FILE[at + 1]), u32::from(FILE[at + 2])]
}

pub(super) fn dxgi_storage(format: u32) -> u8 {
    FILE[DXGI_AT..].get(format as usize).copied().unwrap_or(0)
}
