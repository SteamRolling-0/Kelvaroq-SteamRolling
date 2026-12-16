// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::facts::{self, MicroTile};
use super::{Dimension, Error, Layout, Mip, PlaneDesc, TailPlacement};

const MAX_EDGE: u32 = 16384;
const MAX_LEVELS: u32 = 16;
const ROW_ALIGNMENT: u32 = 256;

impl Layout {
    pub fn new(desc: &PlaneDesc) -> Result<Layout, Error> {
        match accepted_block_log2(desc).ok_or(Error::Invalid)? {
            0 => Ok(place_rows(desc)),
            size_log2 => Ok(Blocks::of(desc, size_log2).place()),
        }
    }
}

fn accepted_block_log2(desc: &PlaneDesc) -> Option<u32> {
    let size_log2 = desc.swizzle.block_size_log2()?;
    let edges = 1..=MAX_EDGE;
    let extent_ok = edges.contains(&desc.width)
        && edges.contains(&desc.height)
        && edges.contains(&desc.depth)
        && (1..=MAX_LEVELS).contains(&desc.mips);
    let element_ok = matches!(desc.element_bytes, 1 | 2 | 4 | 8 | 16) && matches!(desc.block, 1 | 4);
    let samples_ok = matches!(desc.samples, 1 | 2 | 4 | 8)
        && (desc.samples == 1 || (desc.dimension == Dimension::Tex2d && desc.mips == 1));
    let kind_ok = match desc.dimension {
        Dimension::Tex1d => desc.height == 1,
        Dimension::Tex2d => true,
        Dimension::Tex3d => facts::allowed_in_volume(desc.swizzle.0),
    };
    (extent_ok && element_ok && samples_ok && kind_ok).then_some(size_log2)
}

#[derive(Clone, Copy)]
struct LevelSize {
    seen: [u32; 3],
    padded: [u32; 2],
}

impl LevelSize {
    fn of(desc: &PlaneDesc, level: u32) -> LevelSize {
        let seen = |texels: u32, side: u32| (texels >> level).max(1).div_ceil(side);
        let padded = |texels: u32| texels.max(1).div_ceil(desc.block).div_ceil(1 << level);
        let depth = if desc.dimension == Dimension::Tex3d { seen(desc.depth, 1) } else { 1 };
        LevelSize {
            seen: [seen(desc.width, desc.block), seen(desc.height, desc.block), depth],
            padded: [padded(desc.width), padded(desc.height)],
        }
    }

    fn entry(&self, pitch: u32, rows: u32, depth_pitch: u32) -> Mip {
        let [width, height, depth] = self.seen;
        Mip { width, height, depth, pitch, rows, depth_pitch, offset: 0, tail: None }
    }
}

fn stack_smallest_first(levels: &mut [Mip], start: u64, bytes: impl Fn(&Mip) -> u64) -> u64 {
    levels.iter_mut().rev().fold(start, |at, level| {
        level.offset = at;
        at + bytes(level)
    })
}

fn layer_bytes(level: &Mip, element_bytes: u32) -> u64 {
    u64::from(level.pitch) * u64::from(level.rows) * u64::from(element_bytes)
}

fn place_rows(desc: &PlaneDesc) -> Layout {
    let align = ROW_ALIGNMENT / desc.element_bytes;
    let depth_pitch = if desc.dimension == Dimension::Tex3d { desc.depth } else { 1 };
    let mut mips: Vec<Mip> = (0..desc.mips)
        .map(|level| {
            let size = LevelSize::of(desc, level);
            size.entry(size.padded[0].next_multiple_of(align), size.padded[1], depth_pitch)
        })
        .collect();
    let slice_size = stack_smallest_first(&mut mips, 0, |level| layer_bytes(level, desc.element_bytes));
    Layout {
        desc: *desc,
        block: [align, 1, 1],
        thick: false,
        slices: desc.depth,
        slice_size,
        size: slice_size * u64::from(desc.depth),
        alignment: u64::from(ROW_ALIGNMENT),
        first_tail_mip: desc.mips,
        mips,
    }
}

fn thin_block(e: u32, size_log2: u32, samples_log2: u32) -> [u32; 3] {
    let bits = size_log2 - e - samples_log2;
    let wide = samples_log2.is_multiple_of(2) || !size_log2.is_multiple_of(2);
    let across = (bits + u32::from(wide)) / 2;
    [1 << across, 1 << (bits - across), 1]
}

fn thick_block(e: u32, size_log2: u32) -> [u32; 3] {
    let mut block = facts::thick_base(e);
    for bit in 0..size_log2 - 10 {
        block[2 - (bit % 3) as usize] <<= 1;
    }
    block
}

fn tail_slot_offset(slot: u32) -> u32 {
    if slot > 6 { 16 << slot } else { slot << 8 }
}

fn tail_cell(offset: u32) -> (u32, u32) {
    (0..6).fold((0, 0), |(x, y), k| {
        (x | (((offset >> (9 + 2 * k)) & 1) << k), y | (((offset >> (8 + 2 * k)) & 1) << k))
    })
}

fn halved(start: u32, times: usize, floor: u32) -> u32 {
    if times == 0 { start } else { (start >> times).max(floor) }
}

struct Blocks<'a> {
    desc: &'a PlaneDesc,
    size_log2: u32,
    e: u32,
    volume: bool,
    thick: bool,
    tile: MicroTile,
    block: [u32; 3],
}

impl Blocks<'_> {
    fn of(desc: &PlaneDesc, size_log2: u32) -> Blocks<'_> {
        let e = desc.element_bytes.trailing_zeros();
        let volume = desc.dimension == Dimension::Tex3d;
        let tile = facts::micro_tile(desc.swizzle.0);
        let thick = volume && matches!(tile, MicroTile::Standard | MicroTile::Display);
        let block = if thick {
            thick_block(e, size_log2)
        } else {
            thin_block(e, size_log2, desc.samples.trailing_zeros())
        };
        Blocks { desc, size_log2, e, volume, thick, tile, block }
    }

    fn place(&self) -> Layout {
        let padded_depth = self.desc.depth.next_multiple_of(self.block[2]);
        let (mips, first_tail_mip, layer_bytes) =
            if self.desc.mips == 1 { self.place_one(padded_depth) } else { self.place_chain() };
        let slice_size = layer_bytes * if self.thick { u64::from(self.block[2]) } else { 1 };
        let slices = padded_depth / self.block[2];
        Layout {
            desc: *self.desc,
            block: self.block,
            thick: self.thick,
            slices,
            slice_size,
            size: slice_size * u64::from(slices),
            alignment: 1 << self.size_log2,
            first_tail_mip,
            mips,
        }
    }

    fn whole_blocks(&self, size: &LevelSize) -> (u32, u32) {
        (size.padded[0].next_multiple_of(self.block[0]), size.padded[1].next_multiple_of(self.block[1]))
    }

    fn thick_depth_at(&self, level: u32) -> u32 {
        if self.thick { self.desc.depth.max(1).div_ceil(1 << level) } else { 1 }
    }

    fn place_one(&self, padded_depth: u32) -> (Vec<Mip>, u32, u64) {
        let size = LevelSize::of(self.desc, 0);
        let (pitch, rows) = self.whole_blocks(&size);
        let level = size.entry(pitch, rows, if self.volume { padded_depth } else { 1 });
        let bytes = layer_bytes(&level, self.desc.element_bytes) * u64::from(self.desc.samples);
        (vec![level], 1, bytes)
    }

    fn place_chain(&self) -> (Vec<Mip>, u32, u64) {
        let d = self.desc;
        let block_bytes = 1u64 << self.size_log2;
        let capacity = self.tail_capacity();
        let tail_shape = self.tail_shape();
        let fit = self.tail_fit(tail_shape);
        let first_tail = (0..d.mips)
            .find(|&level| {
                let padded = LevelSize::of(d, level).padded;
                padded[0] <= fit[0] && padded[1] <= fit[1] && d.mips - level <= capacity
            })
            .unwrap_or(d.mips);
        let mut mips: Vec<Mip> = (0..first_tail)
            .map(|level| {
                let size = LevelSize::of(d, level);
                let (pitch, rows) = self.whole_blocks(&size);
                let depth_pitch =
                    if self.volume { self.thick_depth_at(level).next_multiple_of(self.block[2]) } else { 1 };
                size.entry(pitch, rows, depth_pitch)
            })
            .collect();
        let has_tail = first_tail < d.mips;
        let layers: u64 = mips.iter().map(|level| layer_bytes(level, d.element_bytes)).sum();
        let tail_layer = if has_tail { block_bytes / u64::from(self.block[2]) } else { 0 };
        let depth = u64::from(self.block[2]);
        let start = if has_tail { block_bytes } else { 0 };
        stack_smallest_first(&mut mips, start, |level| layer_bytes(level, d.element_bytes) * depth);
        if has_tail {
            self.place_tail(&mut mips, first_tail, capacity, tail_shape);
        }
        (mips, first_tail, layers + tail_layer)
    }

    fn tail_shape(&self) -> [u32; 3] {
        let halved = match (self.thick, self.size_log2 % 3) {
            (false, _) | (true, 1) => 0,
            (true, 0) => 1,
            (true, _) => 2,
        };
        let mut shape = self.block;
        shape[halved] /= 2;
        shape
    }

    fn tail_capacity(&self) -> u32 {
        let effective = if self.thick { self.size_log2 - (self.size_log2 - 8) / 3 } else { self.size_log2 };
        match effective {
            8 => 0,
            9..=11 => 1 + (1 << (effective - 9)),
            _ => effective - 4,
        }
    }

    fn tail_fit(&self, shape: [u32; 3]) -> [u32; 2] {
        let mut fit = [shape[0], shape[1]];
        if self.tile == MicroTile::Depth && self.e <= 1 {
            let (own, four) = (facts::micro_2d(self.e), facts::micro_2d(2));
            fit[0] /= own[0] / four[0];
            fit[1] /= own[1] / four[1];
        }
        fit
    }

    fn place_tail(&self, mips: &mut Vec<Mip>, first: u32, capacity: u32, shape: [u32; 3]) {
        let micro = if self.thick {
            let m = facts::micro_3d(self.e);
            [m[0], m[1]]
        } else {
            facts::micro_2d(self.e)
        };
        let depth_step = facts::micro_3d(self.e)[2];
        for (k, level) in (first..self.desc.mips).enumerate() {
            let offset = tail_slot_offset(capacity - 1 - k as u32);
            let (x, y) = tail_cell(offset);
            let depth_pitch = if self.thick { self.thick_depth_at(level).next_multiple_of(depth_step) } else { 1 };
            let entry = LevelSize::of(self.desc, level).entry(
                halved(shape[0], k, micro[0]),
                halved(shape[1], k, micro[1]),
                depth_pitch,
            );
            mips.push(Mip { tail: Some(TailPlacement { offset, x: x * micro[0], y: y * micro[1] }), ..entry });
        }
    }
}
