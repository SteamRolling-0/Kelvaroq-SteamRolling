// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Format;
use super::facts::{BC1_CODES, BC4_CODES, SIMPLE_SHAPES, SimpleShape};
use super::history::{History, references};
use super::lanes::Records;
use super::tables::{RankTable, Tables};

#[derive(Clone, Copy)]
pub(super) struct SimpleBlock {
    pub(super) ends: [u8; 8],
    pub(super) indices: [u8; 32],
}

impl SimpleBlock {
    pub(super) const NULL: SimpleBlock = SimpleBlock { ends: [0; 8], indices: [0; 32] };
}

#[derive(Clone, Copy)]
enum Spread {
    Quad,
    Pair,
}

struct IndexRun {
    ranks: RankTable,
    spread: Spread,
    first_symbol: usize,
    symbols: usize,
    first_index: usize,
}

struct Recipe {
    ends: &'static [usize],
    runs: &'static [IndexRun],
}

static RECIPES: [Recipe; 4] = [
    Recipe {
        ends: &[2, 3, 4, 5, 6, 7],
        runs: &[IndexRun { ranks: RankTable::BC1_COLOUR, spread: Spread::Quad, first_symbol: 8, symbols: 4, first_index: 0 }],
    },
    Recipe {
        ends: &[14, 16, 18, 15, 17, 19, 4, 5],
        runs: &[
            IndexRun { ranks: RankTable::BC3_ALPHA, spread: Spread::Pair, first_symbol: 6, symbols: 8, first_index: 0 },
            IndexRun { ranks: RankTable::BC3_COLOUR, spread: Spread::Quad, first_symbol: 20, symbols: 4, first_index: 16 },
        ],
    },
    Recipe {
        ends: &[2, 3],
        runs: &[IndexRun { ranks: RankTable::BC4, spread: Spread::Pair, first_symbol: 4, symbols: 8, first_index: 0 }],
    },
    Recipe {
        ends: &[4, 5, 6, 7],
        runs: &[IndexRun { ranks: RankTable::BC5, spread: Spread::Pair, first_symbol: 8, symbols: 16, first_index: 0 }],
    },
];

fn low_bits(width: u8) -> u8 {
    ((1u16 << width) - 1) as u8
}

fn index_masks(shape: &SimpleShape) -> [u8; 32] {
    let (three, two) = (usize::from(shape.three_bit), usize::from(shape.two_bit));
    std::array::from_fn(|k| {
        if k < three {
            low_bits(3)
        } else if k < three + two {
            low_bits(2)
        } else {
            0
        }
    })
}

pub(super) fn rebuild(format: Format, records: &Records, dst: &mut [u8], tables: &Tables) {
    let history = History::new(SimpleBlock::NULL, tables.simple_dictionary(format as usize));
    rebuild_into(format, records, dst, tables, history);
}

pub(super) fn rebuild_fast(format: Format, records: &Records, dst: &mut [u8], tables: &Tables, blocks: usize) {
    let history = History::sized(SimpleBlock::NULL, tables.simple_dictionary(format as usize), blocks);
    rebuild_into(format, records, dst, tables, history);
}

fn rebuild_into(format: Format, records: &Records, dst: &mut [u8], tables: &Tables, mut history: History<'_, SimpleBlock>) {
    let row = format as usize;
    let (shape, recipe) = (&SIMPLE_SHAPES[row], &RECIPES[row]);
    let end_masks = shape.end_widths.map(low_bits);
    let index_masks = index_masks(shape);
    for (n, (record, out)) in records.each().zip(dst.chunks_exact_mut(format.block_bytes())).enumerate() {
        let (end_ref, index_ref) = references(record, shape.paired);
        let residual = residual_of(recipe, shape, record, tables);
        let ends = history.named(n, end_ref).ends;
        let indices = history.named(n, index_ref).indices;
        let block = SimpleBlock {
            ends: std::array::from_fn(|k| residual.ends[k].wrapping_add(ends[k]) & end_masks[k]),
            indices: std::array::from_fn(|k| residual.indices[k].wrapping_add(indices[k]) & index_masks[k]),
        };
        history.keep(n, block);
        let (first, second) = block.indices.split_at(16);
        let ends = &block.ends;
        let halves = match format {
            Format::Bc1 => [colour_half(ends, first), 0],
            Format::Bc3 => [channel_half(ends[6], ends[7], first), colour_half(ends, second)],
            Format::Bc4 => [channel_half(ends[0], ends[1], first), 0],
            _ => [channel_half(ends[0], ends[1], first), channel_half(ends[2], ends[3], second)],
        };
        for (bytes, half) in out.chunks_exact_mut(8).zip(halves) {
            bytes.copy_from_slice(&half.to_le_bytes());
        }
    }
}

fn residual_of(recipe: &Recipe, shape: &SimpleShape, record: &[u8], tables: &Tables) -> SimpleBlock {
    let mut residual = SimpleBlock::NULL;
    for (end, (&at, &width)) in residual.ends.iter_mut().zip(recipe.ends.iter().zip(&shape.end_widths)) {
        let (v, mask) = (record[at], low_bits(width));
        *end = ((v >> 1) ^ (v & 1).wrapping_neg()) & mask;
    }
    for run in recipe.runs {
        let ranks = tables.ranks(run.ranks);
        let symbols = &record[run.first_symbol..run.first_symbol + run.symbols];
        let indices = &mut residual.indices[run.first_index..];
        for (n, &symbol) in symbols.iter().enumerate() {
            match run.spread {
                Spread::Quad => {
                    let value = ranks[usize::from(symbol)];
                    for k in 0..4 {
                        let pixel = (n / 2 * 2 + k / 2) * 4 + n % 2 * 2 + k % 2;
                        indices[pixel] = (value >> (2 * k)) & 3;
                    }
                }
                Spread::Pair => {
                    let value = ranks[usize::from(symbol & 63)];
                    indices[2 * n] = value & 7;
                    indices[2 * n + 1] = (value >> 4) & 7;
                }
            }
        }
    }
    residual
}

fn colour_half(ends: &[u8; 8], indices: &[u8]) -> u64 {
    let rgb565 = |e: &[u8]| (u64::from(e[0]) << 11) | (u64::from(e[1]) << 5) | u64::from(e[2]);
    indices.iter().enumerate().fold(rgb565(&ends[..3]) | (rgb565(&ends[3..6]) << 16), |half, (p, &ix)| {
        half | (u64::from(BC1_CODES[usize::from(ix & 3)]) << (32 + 2 * p))
    })
}

fn channel_half(first: u8, second: u8, indices: &[u8]) -> u64 {
    let ends = u64::from(first ^ 0x80) | (u64::from(second ^ 0x80) << 8);
    indices.iter().enumerate().fold(ends, |half, (p, &ix)| {
        half | (u64::from(BC4_CODES[usize::from(ix & 7)]) << (16 + 3 * p))
    })
}
