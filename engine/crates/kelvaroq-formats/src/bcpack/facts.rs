// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::hex_facts::decode_hex;

pub(super) const FORMAT_NUMBERS: [u8; 6] = [1, 3, 4, 5, 6, 7];
const MAX_FIELDS: usize = 24;
const LANE_RECORD: usize = 3 + 16;
const SIMPLE_RECORD: usize = 8 + 3;
const BC7_RECORD: usize = 7;
const BC6H_RECORD: usize = 7;
const PARTITIONS: usize = 64;
const BC6H_ROWS: usize = 15;

const MAGIC: &[u8; 8] = b"KVBCFMT1";
const LANES_AT: usize = MAGIC.len();
const BC1_CODES_AT: usize = LANES_AT + FORMAT_NUMBERS.len() * LANE_RECORD;
const BC4_CODES_AT: usize = BC1_CODES_AT + 4;
const SIMPLE_AT: usize = BC4_CODES_AT + 8;
const BC7_AT: usize = SIMPLE_AT + 4 * SIMPLE_RECORD;
const ANCHOR_2_AT: usize = BC7_AT + 8 * BC7_RECORD;
const ANCHOR_3A_AT: usize = ANCHOR_2_AT + PARTITIONS;
const ANCHOR_3B_AT: usize = ANCHOR_3A_AT + PARTITIONS;
const BC6H_AT: usize = ANCHOR_3B_AT + PARTITIONS;
const BC6H_LAYOUTS_AT: usize = BC6H_AT + BC6H_ROWS * BC6H_RECORD;

const FILE: [u8; 1529] = decode_hex(include_str!("../bcpack-format.hex"));

const _: () = {
    let mut k = 0;
    while k < MAGIC.len() {
        assert!(FILE[k] == MAGIC[k], "bcpack-format.hex: not a BCPack format file");
        k += 1;
    }
    let mut f = 0;
    while f < FORMAT_NUMBERS.len() {
        assert!(FILE[LANES_AT + LANE_RECORD * f] == FORMAT_NUMBERS[f], "bcpack-format.hex: formats out of order");
        f += 1;
    }
};

#[derive(Clone, Copy)]
pub(super) struct LaneSet {
    pub(super) count: usize,
    pub(super) per_block: usize,
    pub(super) widths: [u8; 16],
}

pub(super) static LANE_SETS: [LaneSet; 6] = {
    let mut sets = [LaneSet { count: 0, per_block: 0, widths: [0; 16] }; 6];
    let mut f = 0;
    while f < sets.len() {
        let at = LANES_AT + LANE_RECORD * f;
        sets[f].count = FILE[at + 1] as usize;
        sets[f].per_block = FILE[at + 2] as usize;
        let mut lane = 0;
        while lane < 16 {
            sets[f].widths[lane] = FILE[at + 3 + lane];
            lane += 1;
        }
        assert!(sets[f].count <= 16 && sets[f].per_block > 0, "bcpack-format.hex: a bad lane set");
        f += 1;
    }
    sets
};

pub(super) static BC1_CODES: [u8; 4] = slice_of(BC1_CODES_AT);
pub(super) static BC4_CODES: [u8; 8] = slice_of(BC4_CODES_AT);

#[derive(Clone, Copy)]
pub(super) struct SimpleShape {
    pub(super) end_widths: [u8; 8],
    pub(super) three_bit: u8,
    pub(super) two_bit: u8,
    pub(super) paired: bool,
}

pub(super) static SIMPLE_SHAPES: [SimpleShape; 4] = {
    let mut shapes = [SimpleShape { end_widths: [0; 8], three_bit: 0, two_bit: 0, paired: false }; 4];
    let mut f = 0;
    while f < shapes.len() {
        let at = SIMPLE_AT + SIMPLE_RECORD * f;
        let mut k = 0;
        while k < 8 {
            shapes[f].end_widths[k] = FILE[at + k];
            k += 1;
        }
        shapes[f].three_bit = FILE[at + 8];
        shapes[f].two_bit = FILE[at + 9];
        shapes[f].paired = FILE[at + 10] != 0;
        f += 1;
    }
    shapes
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Parity {
    None,
    PerEndpoint,
    PerSubset,
}

#[derive(Clone, Copy)]
pub(super) struct Bc7Mode {
    pub(super) precision: [u8; 4],
    pub(super) set_widths: [u8; 2],
    pub(super) parity: Parity,
}

pub(super) static BC7_MODES: [Bc7Mode; 8] = {
    let mut modes = [Bc7Mode { precision: [0; 4], set_widths: [0; 2], parity: Parity::None }; 8];
    let mut m = 0;
    while m < modes.len() {
        let at = BC7_AT + BC7_RECORD * m;
        modes[m].precision = [FILE[at], FILE[at + 1], FILE[at + 2], FILE[at + 3]];
        modes[m].set_widths = [FILE[at + 4], FILE[at + 5]];
        modes[m].parity = match FILE[at + 6] {
            0 => Parity::None,
            1 => Parity::PerEndpoint,
            _ => Parity::PerSubset,
        };
        m += 1;
    }
    modes
};

pub(super) static ANCHOR_2: [u8; PARTITIONS] = slice_of(ANCHOR_2_AT);
pub(super) static ANCHOR_3A: [u8; PARTITIONS] = slice_of(ANCHOR_3A_AT);
pub(super) static ANCHOR_3B: [u8; PARTITIONS] = slice_of(ANCHOR_3B_AT);

#[derive(Clone, Copy)]
pub(super) struct Bc6Field {
    pub(super) channel: u8,
    pub(super) end: u8,
    pub(super) first_bit: u8,
    pub(super) len: u8,
}

pub(super) const PARTITION_CHANNEL: u8 = 3;

#[derive(Clone, Copy)]
pub(super) struct Bc6Mode {
    pub(super) precision: [u8; 4],
    pub(super) mode_value: u8,
    pub(super) mode_bits: u8,
    pub(super) index_width: u8,
    pub(super) fields: [Bc6Field; MAX_FIELDS],
    pub(super) field_count: usize,
}

pub(super) static BC6H_MODES: [Bc6Mode; BC6H_ROWS] = {
    let empty = Bc6Field { channel: 0, end: 0, first_bit: 0, len: 0 };
    let mut modes = [Bc6Mode {
        precision: [0; 4],
        mode_value: 0,
        mode_bits: 0,
        index_width: 0,
        fields: [empty; MAX_FIELDS],
        field_count: 0,
    }; BC6H_ROWS];
    let mut layout = BC6H_LAYOUTS_AT;
    let mut m = 0;
    while m < modes.len() {
        let at = BC6H_AT + BC6H_RECORD * m;
        modes[m].precision = [FILE[at], FILE[at + 1], FILE[at + 2], FILE[at + 3]];
        modes[m].mode_value = FILE[at + 4];
        modes[m].mode_bits = FILE[at + 5];
        modes[m].index_width = FILE[at + 6];
        if m > 0 {
            let count = FILE[layout] as usize;
            assert!(count <= MAX_FIELDS, "bcpack-format.hex: a BC6H header with too many fields");
            layout += 1;
            let mut k = 0;
            while k < count {
                modes[m].fields[k] = Bc6Field {
                    channel: FILE[layout],
                    end: FILE[layout + 1],
                    first_bit: FILE[layout + 2],
                    len: FILE[layout + 3],
                };
                layout += 4;
                k += 1;
            }
            modes[m].field_count = count;
        }
        m += 1;
    }
    assert!(layout == FILE.len(), "bcpack-format.hex: BC6H header layouts of the wrong length");
    modes
};

const fn slice_of<const N: usize>(at: usize) -> [u8; N] {
    let mut bytes = [0; N];
    let mut k = 0;
    while k < N {
        bytes[k] = FILE[at + k];
        k += 1;
    }
    bytes
}
