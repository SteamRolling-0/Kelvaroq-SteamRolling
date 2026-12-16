// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::ShaderError;
use crate::dxbc::u32_at;

const BITCODE_MAGIC: [u8; 4] = [0x42, 0x43, 0xC0, 0xDE];
const DXIL_MAGIC: [u8; 4] = *b"DXIL";
const HEADER_BYTES: usize = 24;
const SIZE_AT: usize = 0x04;
const DXIL_MAGIC_AT: usize = 0x08;
const DXIL_VERSION_AT: usize = 0x0C;
const BITCODE_OFFSET_AT: usize = 0x10;
const BITCODE_SIZE_AT: usize = 0x14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderKind {
    Pixel,
    Vertex,
    Geometry,
    Hull,
    Domain,
    Compute,
    Library,
    RayGeneration,
    Intersection,
    AnyHit,
    ClosestHit,
    Miss,
    Callable,
    Mesh,
    Amplification,
    Node,
    Unknown(u16),
}

impl ShaderKind {
    const NUMBERED: [ShaderKind; 16] = [
        ShaderKind::Pixel,
        ShaderKind::Vertex,
        ShaderKind::Geometry,
        ShaderKind::Hull,
        ShaderKind::Domain,
        ShaderKind::Compute,
        ShaderKind::Library,
        ShaderKind::RayGeneration,
        ShaderKind::Intersection,
        ShaderKind::AnyHit,
        ShaderKind::ClosestHit,
        ShaderKind::Miss,
        ShaderKind::Callable,
        ShaderKind::Mesh,
        ShaderKind::Amplification,
        ShaderKind::Node,
    ];

    fn numbered(number: u16) -> Self {
        Self::NUMBERED.get(usize::from(number)).copied().unwrap_or(ShaderKind::Unknown(number))
    }
}

#[derive(Debug, Clone)]
pub struct DxilProgram<'a> {
    pub kind: ShaderKind,
    pub shader_model: (u8, u8),
    pub dxil_version: u32,
    pub bitcode: &'a [u8],
    pub prefix: &'a [u8],
    pub trailer: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct XboxExtras {
    pub xdat: bool,
    pub xbop: bool,
}

impl<'a> DxilProgram<'a> {
    pub fn parse(part: &'a [u8]) -> Result<Self, ShaderError> {
        let version = u32_at(part, 0)?;
        let size = 4 * u32_at(part, SIZE_AT)? as usize;
        if !(HEADER_BYTES..=part.len()).contains(&size) {
            return Err(ShaderError::Malformed("program size disagrees with part size"));
        }
        let program = &part[..size];
        if program[DXIL_MAGIC_AT..DXIL_MAGIC_AT + 4] != DXIL_MAGIC {
            return Err(ShaderError::Malformed("missing DXIL magic"));
        }
        let dxil_version = u32_at(program, DXIL_VERSION_AT)?;
        let start = DXIL_MAGIC_AT + u32_at(program, BITCODE_OFFSET_AT)? as usize;
        let len = u32_at(program, BITCODE_SIZE_AT)? as usize;
        let bitcode = program
            .get(start..)
            .and_then(|rest| rest.get(..len))
            .ok_or(ShaderError::Malformed("bitcode out of bounds"))?;
        if !bitcode.starts_with(&BITCODE_MAGIC) {
            return Err(ShaderError::Malformed("bitcode lacks LLVM magic"));
        }
        let prefix = program.get(HEADER_BYTES..start).ok_or(ShaderError::Malformed("bitcode offset too small"))?;
        let trailer = &program[start + len..];
        Ok(DxilProgram {
            kind: ShaderKind::numbered((version >> 16) as u16),
            shader_model: ((version >> 4 & 0xF) as u8, (version & 0xF) as u8),
            dxil_version,
            bitcode,
            prefix,
            trailer,
        })
    }

    pub fn is_standard_layout(&self) -> bool {
        self.prefix.is_empty() && self.trailer.is_empty()
    }

    pub fn xbox_extras(&self) -> XboxExtras {
        XboxExtras {
            xdat: self.prefix.starts_with(b"XDAT"),
            xbop: self.trailer.windows(4).any(|w| w == b"xbop"),
        }
    }
}

#[cfg(test)]
mod contract_tests;
