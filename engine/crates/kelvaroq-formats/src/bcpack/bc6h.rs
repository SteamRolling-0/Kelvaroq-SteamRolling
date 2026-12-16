// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Error;
use super::bits::{BlockWriter, add_aligned, add_index, aligned_reference, pixel_pair};
use super::facts::{ANCHOR_2, BC6H_MODES, Bc6Mode, PARTITION_CHANNEL};
use super::history::{History, references};
use super::lanes::Records;
use super::tables::Tables;

#[derive(Clone, Copy)]
pub(super) struct Bc6Block {
    pub(super) ends: [[u16; 3]; 4],
    pub(super) mode: u8,
    pub(super) indices: [i16; 16],
}

impl Bc6Block {
    const NULL: Bc6Block = Bc6Block { ends: [[0; 3]; 4], mode: 11, indices: [0; 16] };
}

const FIRST_SINGLE_MODE: u8 = 11;

fn index_width(mode: u8) -> u32 {
    BC6H_MODES.get(usize::from(mode)).map_or(0, |m| u32::from(m.index_width))
}

pub(super) fn rebuild(records: &Records, dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    rebuild_into(records, dst, History::new(Bc6Block::NULL, tables.bc6h_dictionary()), false)
}

pub(super) fn rebuild_fast(records: &Records, dst: &mut [u8], tables: &Tables, blocks: usize) -> Result<(), Error> {
    let history = History::sized(Bc6Block::NULL, tables.bc6h_dictionary(), blocks);
    rebuild_into(records, dst, history, true)
}

fn rebuild_into(records: &Records, dst: &mut [u8], mut history: History<'_, Bc6Block>, fast: bool) -> Result<(), Error> {
    for (n, (s, out)) in records.each().zip(dst.chunks_exact_mut(16)).enumerate() {
        let mode = s[30].wrapping_add(1);
        let facts = match mode {
            1..=14 => &BC6H_MODES[usize::from(mode)],
            _ => return Err(Error("BC6H mode out of range")),
        };
        let two = mode < FIRST_SINGLE_MODE;
        let shifts = facts.precision.map(|bits| 16 - u32::from(bits));
        let (end_ref, index_ref) = references(s, true);
        let (end_reference, index_reference) = (history.named(n, end_ref), history.named(n, index_ref));
        let block = if fast {
            Bc6Block {
                ends: rebuild_ends_fast(s, two, &shifts, end_reference),
                mode,
                indices: rebuild_indices_fast(s, index_width(mode), index_reference),
            }
        } else {
            Bc6Block {
                ends: rebuild_ends(s, two, &shifts, end_reference),
                mode,
                indices: rebuild_indices(s, index_width(mode), index_reference),
            }
        };
        history.keep(n, block);
        out.copy_from_slice(&write_block(&block, facts, &shifts, s[31] & 31, two));
    }
    Ok(())
}

fn weave16(even: u8, odd: u8) -> u16 {
    (0..8).fold(0, |v, k| v | (u16::from((even >> k) & 1) << (2 * k)) | (u16::from((odd >> k) & 1) << (2 * k + 1)))
}

fn unzigzag(v: u16) -> u16 {
    (v >> 1) ^ (v & 1).wrapping_neg()
}

fn rebuild_ends(s: &[u8], two: bool, shifts: &[u32; 4], reference: &Bc6Block) -> [[u16; 3]; 4] {
    let wide = |at: usize| unzigzag(weave16(s[at], s[at + 1]));
    let narrow = |at: usize| if two { unzigzag(u16::from(s[at])) } else { 0 };
    let residuals = [
        [wide(4), wide(6), wide(8)],
        [wide(10), wide(12), wide(14)],
        [narrow(16), narrow(18), narrow(20)],
        [narrow(17), narrow(19), narrow(21)],
    ];
    let mut ends = [[0u16; 3]; 4];
    let rebuilt = if two { 4 } else { 2 };
    for (e, (end, residual)) in ends.iter_mut().zip(&residuals).enumerate().take(rebuilt) {
        for c in 0..3 {
            let shift = if e == 0 { shifts[0] } else { shifts[1 + c] };
            end[c] = reference.ends[e][c].wrapping_add(residual[c] << shift) & (u16::MAX << shift);
        }
    }
    if !two {
        for c in 0..3 {
            ends[2][c] = (ends[0][c] >> shifts[0]) << shifts[1];
        }
        ends[3] = ends[1];
    }
    ends
}

#[inline]
fn spread8(v: u8) -> u16 {
    let x = u16::from(v);
    let x = (x | (x << 4)) & 0x0F0F;
    let x = (x | (x << 2)) & 0x3333;
    (x | (x << 1)) & 0x5555
}

fn rebuild_ends_fast(s: &[u8], two: bool, shifts: &[u32; 4], reference: &Bc6Block) -> [[u16; 3]; 4] {
    let wide = |at: usize| unzigzag(spread8(s[at]) | (spread8(s[at + 1]) << 1));
    let narrow = |at: usize| if two { unzigzag(u16::from(s[at])) } else { 0 };
    let residuals = [
        [wide(4), wide(6), wide(8)],
        [wide(10), wide(12), wide(14)],
        [narrow(16), narrow(18), narrow(20)],
        [narrow(17), narrow(19), narrow(21)],
    ];
    let mut ends = [[0u16; 3]; 4];
    let rebuilt = if two { 4 } else { 2 };
    for (e, (end, residual)) in ends.iter_mut().zip(&residuals).enumerate().take(rebuilt) {
        for c in 0..3 {
            let shift = if e == 0 { shifts[0] } else { shifts[1 + c] };
            end[c] = reference.ends[e][c].wrapping_add(residual[c] << shift) & (u16::MAX << shift);
        }
    }
    if !two {
        for c in 0..3 {
            ends[2][c] = (ends[0][c] >> shifts[0]) << shifts[1];
        }
        ends[3] = ends[1];
    }
    ends
}

fn rebuild_indices_fast(s: &[u8], width: u32, reference: &Bc6Block) -> [i16; 16] {
    if width == 0 || width > 16 {
        return rebuild_indices(s, width, reference);
    }
    let shift = 16 - width;
    let base = aligned_reference(reference.indices, index_width(reference.mode));
    let mut indices = [0i16; 16];
    for (k, &symbol) in s[22..30].iter().enumerate() {
        let [a, b] = pixel_pair(symbol, k < 6);
        indices[2 * k] = add_aligned(a, shift, base[2 * k]);
        indices[2 * k + 1] = add_aligned(b, shift, base[2 * k + 1]);
    }
    indices
}

fn rebuild_indices(s: &[u8], width: u32, reference: &Bc6Block) -> [i16; 16] {
    let reference_width = index_width(reference.mode);
    let mut indices = [0i16; 16];
    for (k, &symbol) in s[22..30].iter().enumerate() {
        for (h, &residual) in pixel_pair(symbol, k < 6).iter().enumerate() {
            let p = 2 * k + h;
            indices[p] = add_index(residual, width, reference.indices[p], reference_width);
        }
    }
    indices
}

fn write_block(block: &Bc6Block, facts: &Bc6Mode, shifts: &[u32; 4], partition: u8, two: bool) -> [u8; 16] {
    let mut out = BlockWriter::default();
    out.put(u64::from(facts.mode_value), u32::from(facts.mode_bits));
    for field in &facts.fields[..facts.field_count] {
        let len = u32::from(field.len);
        if field.channel == PARTITION_CHANNEL {
            out.put(u64::from(partition), len);
            continue;
        }
        let (end, channel) = (usize::from(field.end), usize::from(field.channel));
        let shift = if end == 0 { shifts[0] } else { shifts[1 + channel] };
        out.put(u64::from(((block.ends[end][channel] ^ 0x8000) >> shift) >> field.first_bit), len);
    }
    let width = u32::from(facts.index_width);
    let anchor = if two { usize::from(ANCHOR_2[usize::from(partition)]) } else { 0 };
    for (p, &index) in block.indices.iter().enumerate() {
        let biased = (index as u16).wrapping_add(1 << (width - 1));
        out.put(u64::from(biased), width - u32::from(p == 0 || p == anchor));
    }
    out.bytes()
}
