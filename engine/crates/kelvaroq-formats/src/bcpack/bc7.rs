// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Error;
use super::bits::{BlockWriter, add_aligned, add_index, aligned_reference, pixel_pair};
use super::facts::{ANCHOR_2, ANCHOR_3A, ANCHOR_3B, BC7_MODES, Bc7Mode, Parity};
use super::history::{History, references};
use super::lanes::Records;
use super::tables::Tables;

#[derive(Clone, Copy)]
pub(super) struct Bc7Block {
    pub(super) control: u16,
    pub(super) ends: [[u16; 8]; 3],
    pub(super) widths: [u8; 2],
    pub(super) indices: [[i16; 16]; 2],
}

impl Bc7Block {
    const NULL: Bc7Block = Bc7Block { control: 0, ends: [[0; 8]; 3], widths: [0; 2], indices: [[0; 16]; 2] };
}

const SET_SYMBOLS: [[usize; 4]; 2] = [[22, 24, 26, 28], [12, 14, 16, 20]];

const NO_SYMBOL: u8 = 0;

const END_SYMBOLS: [[[u8; 8]; 3]; 2] = [
    [[4, 5, 6, 7, 8, 9, 10, 11], [12, 13, 14, 15, 16, 17, 18, 19], [20, 21, 0, 0, 0, 0, 0, 0]],
    [[4, 5, 6, 7, 8, 9, 0, 0], [12, 13, 14, 15, 16, 17, 0, 0], [20, 21, 10, 11, 18, 19, 0, 0]],
];

struct Shape {
    mode: usize,
    facts: &'static Bc7Mode,
    subsets: usize,
    rotation: usize,
    partition: usize,
    precision: [u8; 4],
}

impl Shape {
    fn of(control: u16) -> Shape {
        let mode = usize::from(control & 7);
        let facts = &BC7_MODES[mode];
        let rotation = usize::from((control >> 3) & 3);
        let mut precision = facts.precision;
        if rotation != 0 {
            precision.swap(3, rotation - 1);
        } else if facts.parity != Parity::None {
            precision[0] += 1;
        }
        Shape {
            mode,
            facts,
            subsets: usize::from((control & 0xFF) >> 6),
            rotation,
            partition: usize::from((control >> 8) & 63),
            precision,
        }
    }

    fn is_anchor(&self, p: usize) -> bool {
        p == 0
            || match self.subsets {
                2 => p == usize::from(ANCHOR_2[self.partition]),
                3 => p == usize::from(ANCHOR_3A[self.partition]) || p == usize::from(ANCHOR_3B[self.partition]),
                _ => false,
            }
    }
}

pub(super) fn rebuild(records: &Records, dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    let mut history = History::new(Bc7Block::NULL, tables.bc7_dictionary());
    for (n, (s, out)) in records.each().zip(dst.chunks_exact_mut(16)).enumerate() {
        let control = tables.bc7_control((usize::from(s[31] & 15) << 5) | usize::from(s[30] & 31));
        if control == 0 {
            return Err(Error("unused BC7 control code"));
        }
        let shape = Shape::of(control);
        let (end_ref, index_ref) = references(s, true);
        let block = Bc7Block {
            control,
            ends: rebuild_ends(s, &shape, history.named(n, end_ref)),
            widths: shape.facts.set_widths,
            indices: rebuild_indices(s, shape.facts.set_widths, history.named(n, index_ref)),
        };
        history.keep(n, block);
        out.copy_from_slice(&write_block(&block, &shape));
    }
    Ok(())
}

pub(super) fn rebuild_fast(records: &Records, dst: &mut [u8], tables: &Tables, blocks: usize) -> Result<(), Error> {
    let mut history = History::sized(Bc7Block::NULL, tables.bc7_dictionary(), blocks);
    for (n, (s, out)) in records.each().zip(dst.chunks_exact_mut(16)).enumerate() {
        let control = tables.bc7_control((usize::from(s[31] & 15) << 5) | usize::from(s[30] & 31));
        if control == 0 {
            return Err(Error("unused BC7 control code"));
        }
        let shape = Shape::of(control);
        let (end_ref, index_ref) = references(s, true);
        let block = Bc7Block {
            control,
            ends: rebuild_ends(s, &shape, history.named(n, end_ref)),
            widths: shape.facts.set_widths,
            indices: rebuild_indices_fast(s, shape.facts.set_widths, history.named(n, index_ref)),
        };
        history.keep(n, block);
        out.copy_from_slice(&write_block_fast(&block, &shape));
    }
    Ok(())
}

fn rebuild_ends(s: &[u8], shape: &Shape, reference: &Bc7Block) -> [[u16; 8]; 3] {
    let symbols = &END_SYMBOLS[usize::from(shape.subsets == 3)];
    let shared = shape.subsets.min(usize::from((reference.control & 0xFF) >> 6));
    let columns = if shape.precision[3] > 0 { 8 } else { 6 };
    let mut ends = [[0u16; 8]; 3];
    for column in 0..columns {
        let bits = u32::from(shape.precision[column / 2]);
        if bits == 0 {
            continue;
        }
        let shift = 16 - bits;
        let kept = u16::MAX << shift;
        for subset in 0..shape.subsets {
            let at = symbols[subset][column];
            let v = if at == NO_SYMBOL { 0 } else { s[usize::from(at)] };
            let step = (u16::from(v >> 1) ^ if v & 1 != 0 { u16::MAX } else { 0 }) << shift;
            let base = reference.ends[if subset < shared { subset } else { 0 }][column] & kept;
            ends[subset][column] = base.wrapping_add(step);
        }
    }
    ends
}

fn rebuild_indices(s: &[u8], widths: [u8; 2], reference: &Bc7Block) -> [[i16; 16]; 2] {
    let mut indices = [[0i16; 16]; 2];
    for (set, symbols) in SET_SYMBOLS.iter().enumerate() {
        let width = u32::from(widths[set]);
        if width == 0 {
            continue;
        }
        let reference_width = u32::from(reference.widths[set]);
        for (k, &first) in symbols.iter().enumerate() {
            for half in 0..2 {
                for (h, &residual) in pixel_pair(s[first + half], k < 3).iter().enumerate() {
                    let p = 4 * k + 2 * half + h;
                    indices[set][p] = add_index(residual, width, reference.indices[set][p], reference_width);
                }
            }
        }
    }
    indices
}

fn rebuild_indices_fast(s: &[u8], widths: [u8; 2], reference: &Bc7Block) -> [[i16; 16]; 2] {
    if widths.iter().any(|&w| w > 16) {
        return rebuild_indices(s, widths, reference);
    }
    let mut indices = [[0i16; 16]; 2];
    for (set, symbols) in SET_SYMBOLS.iter().enumerate() {
        let width = u32::from(widths[set]);
        if width == 0 {
            continue;
        }
        let shift = 16 - width;
        let base = aligned_reference(reference.indices[set], u32::from(reference.widths[set]));
        let out = &mut indices[set];
        for (k, &first) in symbols.iter().enumerate() {
            for half in 0..2 {
                let [a, b] = pixel_pair(s[first + half], k < 3);
                let p = 4 * k + 2 * half;
                out[p] = add_aligned(a, shift, base[p]);
                out[p + 1] = add_aligned(b, shift, base[p + 1]);
            }
        }
    }
    indices
}

fn anchor_mask(shape: &Shape) -> u32 {
    let bit = |pixel: u8| 1u32.checked_shl(u32::from(pixel)).unwrap_or(0);
    1 | match shape.subsets {
        2 => bit(ANCHOR_2[shape.partition]),
        3 => bit(ANCHOR_3A[shape.partition]) | bit(ANCHOR_3B[shape.partition]),
        _ => 0,
    }
}

fn write_block_fast(block: &Bc7Block, shape: &Shape) -> [u8; 16] {
    let mut out = BlockWriter::default();
    let mode = shape.mode;
    let (partition, rotation) = (shape.partition as u64, shape.rotation as u64);
    out.put(1 << mode, mode as u32 + 1);
    match mode {
        0 => out.put(partition, 4),
        1 | 2 | 3 | 7 => out.put(partition, 6),
        4 => {
            out.put(rotation, 2);
            out.put(u64::from((block.control >> 5) & 1), 1);
        }
        5 => out.put(rotation, 2),
        _ => {}
    }
    let mut channels = [0, 1, 2, 3];
    if shape.rotation != 0 {
        channels.swap(3, shape.rotation - 1);
    }
    let parity = shape.facts.parity;
    let ends = 2 * shape.subsets;
    for channel in channels {
        let bits = u32::from(shape.precision[channel]);
        if bits == 0 {
            continue;
        }
        let parity_bit = u32::from(channel == 0 && parity != Parity::None);
        for e in 0..ends {
            let value = block.ends[e / 2][2 * channel + e % 2] >> (16 - bits);
            out.put(u64::from(value) >> parity_bit, bits - parity_bit);
        }
    }
    let r_shift = 16 - u32::from(shape.precision[0]);
    match parity {
        Parity::PerSubset => {
            for subset in 0..shape.subsets {
                out.put(u64::from((block.ends[subset][0] >> r_shift) & 1), 1);
            }
        }
        Parity::PerEndpoint => {
            for e in 0..ends {
                out.put(u64::from((block.ends[e / 2][e % 2] >> r_shift) & 1), 1);
            }
        }
        Parity::None => {}
    }
    let sets: &[usize] = match mode {
        4 => &[1, 0],
        5 => &[0, 1],
        _ => &[0],
    };
    let anchors = anchor_mask(shape);
    for &set in sets {
        let width = u32::from(block.widths[set]);
        for (p, &index) in block.indices[set].iter().enumerate() {
            out.put(u64::from(index as u16), width - ((anchors >> p) & 1));
        }
    }
    out.bytes()
}

fn write_block(block: &Bc7Block, shape: &Shape) -> [u8; 16] {
    let mut out = BlockWriter::default();
    let mode = shape.mode;
    let (partition, rotation) = (shape.partition as u64, shape.rotation as u64);
    out.put(1 << mode, mode as u32 + 1);
    match mode {
        0 => out.put(partition, 4),
        1 | 2 | 3 | 7 => out.put(partition, 6),
        4 => {
            out.put(rotation, 2);
            out.put(u64::from((block.control >> 5) & 1), 1);
        }
        5 => out.put(rotation, 2),
        _ => {}
    }
    let mut channels = [0, 1, 2, 3];
    if shape.rotation != 0 {
        channels.swap(3, shape.rotation - 1);
    }
    let parity = shape.facts.parity;
    let ends = 2 * shape.subsets;
    for channel in channels {
        let bits = u32::from(shape.precision[channel]);
        if bits == 0 {
            continue;
        }
        let parity_bit = u32::from(channel == 0 && parity != Parity::None);
        for e in 0..ends {
            let value = block.ends[e / 2][2 * channel + e % 2] >> (16 - bits);
            out.put(u64::from(value) >> parity_bit, bits - parity_bit);
        }
    }
    let r_shift = 16 - u32::from(shape.precision[0]);
    match parity {
        Parity::PerSubset => {
            for subset in 0..shape.subsets {
                out.put(u64::from((block.ends[subset][0] >> r_shift) & 1), 1);
            }
        }
        Parity::PerEndpoint => {
            for e in 0..ends {
                out.put(u64::from((block.ends[e / 2][e % 2] >> r_shift) & 1), 1);
            }
        }
        Parity::None => {}
    }
    let sets: &[usize] = match mode {
        4 => &[1, 0],
        5 => &[0, 1],
        _ => &[0],
    };
    for &set in sets {
        let width = u32::from(block.widths[set]);
        for (p, &index) in block.indices[set].iter().enumerate() {
            out.put(u64::from(index as u16), width - u32::from(shape.is_anchor(p)));
        }
    }
    out.bytes()
}
