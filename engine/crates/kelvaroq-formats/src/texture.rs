// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod address;
mod copy;
mod facts;
mod placement;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Swizzle(pub u32);

impl Swizzle {
    pub const LINEAR: Self = Self(0);
    pub const SW_256B_S: Self = Self(1);
    pub const SW_256B_D: Self = Self(2);
    pub const SW_4KB_S: Self = Self(5);
    pub const SW_4KB_D: Self = Self(6);
    pub const SW_64KB_S: Self = Self(9);
    pub const SW_64KB_D: Self = Self(10);
    pub const SW_64KB_S_T: Self = Self(17);
    pub const SW_64KB_D_T: Self = Self(18);
    pub const SW_4KB_S_X: Self = Self(21);
    pub const SW_4KB_D_X: Self = Self(22);
    pub const SW_4KB_R_X: Self = Self(23);
    pub const SW_64KB_Z_X: Self = Self(24);
    pub const SW_64KB_S_X: Self = Self(25);
    pub const SW_64KB_D_X: Self = Self(26);
    pub const SW_64KB_R_X: Self = Self(27);

    pub fn block_size_log2(self) -> Option<u32> {
        facts::block_size_log2(self.0)
    }

    pub fn xor(self) -> bool {
        self.0 >= 16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Tex1d,
    Tex2d,
    Tex3d,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Unsupported,
    TooSmall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaneDesc {
    pub dimension: Dimension,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub mips: u32,
    pub element_bytes: u32,
    pub block: u32,
    pub samples: u32,
    pub swizzle: Swizzle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mip {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub pitch: u32,
    pub rows: u32,
    pub depth_pitch: u32,
    pub offset: u64,
    pub tail: Option<TailPlacement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TailPlacement {
    pub offset: u32,
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub desc: PlaneDesc,
    pub block: [u32; 3],
    pub thick: bool,
    pub slices: u32,
    pub slice_size: u64,
    pub size: u64,
    pub alignment: u64,
    pub first_tail_mip: u32,
    pub mips: Vec<Mip>,
}

impl Layout {
    pub fn supports_addressing(&self) -> bool {
        let swizzle = self.desc.swizzle;
        swizzle == Swizzle::LINEAR || (!swizzle.xor() && self.desc.samples == 1)
    }

    pub fn count_depth_slices(&self, mip: u32) -> u32 {
        self.level(mip).map_or(0, |level| level.depth)
    }

    pub fn bytes_from(&self, first: u32) -> u64 {
        if !self.cuts_at(first) {
            return self.size;
        }
        let small = self.mips.get(first as usize..).unwrap_or_default();
        small.iter().map(|level| self.end_of(level)).fold(0, u64::max).min(self.size)
    }

    fn cuts_at(&self, first: u32) -> bool {
        let desc = &self.desc;
        (1..desc.mips).contains(&first)
            && self.slices == 1
            && !self.thick
            && desc.dimension != Dimension::Tex3d
            && desc.samples == 1
    }

    fn end_of(&self, level: &Mip) -> u64 {
        if level.tail.is_some() {
            return self.alignment;
        }
        let bytes_per_row = u64::from(level.pitch) * u64::from(self.desc.element_bytes);
        level.offset + bytes_per_row * u64::from(level.rows)
    }

    fn level(&self, mip: u32) -> Result<&Mip, Error> {
        self.mips.get(mip as usize).ok_or(Error::Invalid)
    }

    fn require_addresses(&self) -> Result<(), Error> {
        if self.supports_addressing() { Ok(()) } else { Err(Error::Unsupported) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementStorage {
    pub bytes: u32,
    pub block: u32,
    pub stencil: bool,
}

pub fn lookup_dxgi_format(dxgi: u32) -> Option<ElementStorage> {
    let packed = facts::dxgi_storage(dxgi);
    let bytes = u32::from(packed & 0x1F);
    (bytes != 0).then_some(ElementStorage {
        bytes,
        block: if packed & 0x20 != 0 { 4 } else { 1 },
        stencil: packed & 0x40 != 0,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureDesc {
    pub dimension: Dimension,
    pub width: u32,
    pub height: u32,
    pub depth_or_array: u32,
    pub mips: u32,
    pub format: u32,
    pub samples: u32,
    pub swizzle: Swizzle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedPlane {
    pub offset: u64,
    pub stencil: bool,
    pub layout: Layout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texture {
    pub planes: Vec<PlacedPlane>,
    pub size: u64,
    pub alignment: u64,
}

impl Texture {
    pub fn new(desc: &TextureDesc) -> Result<Texture, Error> {
        let storage = lookup_dxgi_format(desc.format).ok_or(Error::Invalid)?;
        let TextureDesc { dimension, width, height, depth_or_array, mips, samples, swizzle, .. } = *desc;
        let plane = PlaneDesc {
            dimension,
            width,
            height,
            depth: depth_or_array,
            mips: if mips == 0 { full_chain(desc) } else { mips },
            element_bytes: storage.bytes,
            block: storage.block,
            samples: samples.max(1),
            swizzle,
        };
        let data = Layout::new(&plane)?;
        let stencil =
            if storage.stencil { Some(Layout::new(&PlaneDesc { element_bytes: 1, ..plane })?) } else { None };
        Ok(Texture::stack(data, stencil))
    }

    fn stack(data: Layout, stencil: Option<Layout>) -> Texture {
        let mut end = data.size;
        let mut alignment = data.alignment;
        let mut planes = vec![PlacedPlane { offset: 0, stencil: false, layout: data }];
        if let Some(layout) = stencil {
            let offset = end.next_multiple_of(layout.alignment);
            end = offset + layout.size;
            alignment = alignment.max(layout.alignment);
            planes.push(PlacedPlane { offset, stencil: true, layout });
        }
        Texture { planes, size: end, alignment }
    }
}

fn full_chain(desc: &TextureDesc) -> u32 {
    let depth = if desc.dimension == Dimension::Tex3d { desc.depth_or_array } else { 1 };
    let longest = desc.width.max(desc.height).max(depth).max(1);
    u32::BITS - longest.leading_zeros()
}
