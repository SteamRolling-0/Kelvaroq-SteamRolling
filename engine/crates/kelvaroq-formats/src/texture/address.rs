// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::facts::{self, ELEMENT_SIZES, INSIDE_ELEMENT, MicroTile, SHAPES};
use super::{Dimension, Error, Layout, Mip};

const THIN_STANDARD: usize = 0;
const THIN_DISPLAY: usize = 1;
const THICK: usize = 2;
const BLOCK_SIZES: usize = 3;
const AXIS_TURNS: [&[usize]; SHAPES] = [&[1, 0], &[1, 0], &[1, 0, 2]];

#[derive(Clone, Copy)]
pub(super) struct AxisBits {
    at: [u8; 16],
    count: u8,
}

impl AxisBits {
    const EMPTY: AxisBits = AxisBits { at: [0; 16], count: 0 };

    pub(super) fn spread(&self, value: u32) -> u64 {
        let mut offset = 0;
        for (k, &bit) in self.at[..usize::from(self.count)].iter().enumerate() {
            offset |= u64::from((value >> k) & 1) << bit;
        }
        offset
    }

    pub(super) fn side_by_side(&self, e: u32) -> u32 {
        let run = self.at[..usize::from(self.count)]
            .iter()
            .zip(e..)
            .take_while(|&(&bit, expected)| u32::from(bit) == expected)
            .count();
        run as u32
    }
}

#[derive(Clone, Copy)]
pub(super) struct BlockBits {
    pub(super) x: AxisBits,
    pub(super) y: AxisBits,
    pub(super) z: AxisBits,
}

const fn build_pattern(shape: usize, e: usize, size_log2: usize) -> BlockBits {
    let micro = facts::micro_bits(shape, e);
    let mut axes = [AxisBits::EMPTY; 3];
    let mut bit = 0;
    while bit < 8 {
        let v = micro[bit];
        if v != INSIDE_ELEMENT {
            let (axis, coordinate) = ((v >> 4) as usize, (v & 15) as usize);
            axes[axis].at[coordinate] = bit as u8;
            if axes[axis].count as usize <= coordinate {
                axes[axis].count = coordinate as u8 + 1;
            }
        }
        bit += 1;
    }
    let turns = AXIS_TURNS[shape];
    while bit < size_log2 {
        let axis = turns[(bit - 8) % turns.len()];
        let next = axes[axis].count as usize;
        axes[axis].at[next] = bit as u8;
        axes[axis].count += 1;
        bit += 1;
    }
    BlockBits { x: axes[0], y: axes[1], z: axes[2] }
}

static PATTERNS: [[[BlockBits; BLOCK_SIZES]; ELEMENT_SIZES]; SHAPES] = {
    let empty = BlockBits { x: AxisBits::EMPTY, y: AxisBits::EMPTY, z: AxisBits::EMPTY };
    let mut all = [[[empty; BLOCK_SIZES]; ELEMENT_SIZES]; SHAPES];
    let mut shape = 0;
    while shape < SHAPES {
        let mut e = 0;
        while e < ELEMENT_SIZES {
            let mut size = 0;
            while size < BLOCK_SIZES {
                all[shape][e][size] = build_pattern(shape, e, 8 + 4 * size);
                size += 1;
            }
            e += 1;
        }
        shape += 1;
    }
    all
};

fn block_bits(thick: bool, tile: MicroTile, e: u32, size_log2: u32) -> &'static BlockBits {
    let shape = match (thick, tile) {
        (true, _) => THICK,
        (false, MicroTile::Display) => THIN_DISPLAY,
        (false, _) => THIN_STANDARD,
    };
    &PATTERNS[shape][e as usize][(size_log2 as usize - 8) / 4]
}

#[derive(Clone, Copy)]
pub(super) struct LevelMap {
    pattern: Pattern,
    slice_size: u64,
    level_offset: u64,
    layers: Option<u32>,
}

#[derive(Clone, Copy)]
enum Pattern {
    Rows {
        row_bytes: u64,
        element_bytes: u64,
    },
    Blocks {
        bits: &'static BlockBits,
        size_log2: u32,
        block: [u32; 3],
        blocks_across: u64,
        origin: [u32; 2],
    },
}

impl LevelMap {
    pub(super) fn new(layout: &Layout, level: &Mip) -> LevelMap {
        let desc = &layout.desc;
        let element_bytes = u64::from(desc.element_bytes);
        let pattern = match desc.swizzle.block_size_log2() {
            Some(size_log2) if size_log2 > 0 => {
                let tile = facts::micro_tile(desc.swizzle.0);
                Pattern::Blocks {
                    bits: block_bits(layout.thick, tile, desc.element_bytes.trailing_zeros(), size_log2),
                    size_log2,
                    block: layout.block,
                    blocks_across: u64::from(level.pitch / layout.block[0]),
                    origin: level.tail.map_or([0, 0], |t| [t.x, t.y]),
                }
            }
            _ => Pattern::Rows { row_bytes: u64::from(level.pitch) * element_bytes, element_bytes },
        };
        LevelMap {
            pattern,
            slice_size: layout.slice_size,
            level_offset: level.offset,
            layers: layout.thick.then_some(layout.block[2]),
        }
    }

    pub(super) fn slice(&self, z: u32) -> (u64, u32) {
        let (slice, inner) = match self.layers {
            Some(layers) => (z / layers, z % layers),
            None => (z, 0),
        };
        (u64::from(slice) * self.slice_size + self.level_offset, inner)
    }

    pub(super) fn row(&self, y: u32, inner: u32) -> u64 {
        match self.pattern {
            Pattern::Rows { row_bytes, .. } => u64::from(y) * row_bytes,
            Pattern::Blocks { bits, size_log2, block, blocks_across, origin } => {
                let y = y + origin[1];
                let block_row = (u64::from(y / block[1]) * blocks_across) << size_log2;
                block_row + (bits.y.spread(y % block[1]) | bits.z.spread(inner))
            }
        }
    }

    pub(super) fn column(&self, x: u32) -> u64 {
        match self.pattern {
            Pattern::Rows { element_bytes, .. } => u64::from(x) * element_bytes,
            Pattern::Blocks { bits, size_log2, block, origin, .. } => {
                let x = x + origin[0];
                (u64::from(x / block[0]) << size_log2) + bits.x.spread(x % block[0])
            }
        }
    }

    pub(super) fn run(&self, width: u32, element_bytes: u32) -> u32 {
        match self.pattern {
            Pattern::Rows { .. } => width,
            Pattern::Blocks { bits, block, origin, .. } => {
                let run = 1 << bits.x.side_by_side(element_bytes.trailing_zeros());
                if origin[0].is_multiple_of(run) && block[0].is_multiple_of(run) { run } else { 1 }
            }
        }
    }
}

impl Layout {
    pub fn locate_element(&self, mip: u32, x: u32, y: u32, z: u32) -> Result<u64, Error> {
        let level = self.level(mip)?;
        let slices = match self.desc.dimension {
            Dimension::Tex3d => level.depth,
            _ => self.slices,
        };
        let inside = x < level.width && y < level.height && z < slices;
        if !inside {
            return Err(Error::Invalid);
        }
        self.require_addresses()?;
        let map = LevelMap::new(self, level);
        let (start, inner) = map.slice(z);
        Ok(start + map.row(y, inner) + map.column(x))
    }
}
