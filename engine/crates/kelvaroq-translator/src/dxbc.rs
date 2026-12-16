// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::{self, Write as _};

use crate::ShaderError;

const MAGIC: [u8; 4] = *b"DXBC";
const HEADER_BYTES: usize = 32;
const DIGEST: std::ops::Range<usize> = 4..20;
const MAJOR_AT: usize = 0x14;
const MINOR_AT: usize = 0x16;
const SIZE_AT: usize = 0x18;
const COUNT_AT: usize = 0x1C;
const PART_HEADER_BYTES: usize = 8;
const MOST_PARTS: u32 = 256;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FourCC(pub [u8; 4]);

const fn tag(name: &[u8; 4]) -> FourCC {
    FourCC(*name)
}

impl FourCC {
    pub const DXIL: FourCC = tag(b"DXIL");
    pub const STAT: FourCC = tag(b"STAT");
    pub const ILDB: FourCC = tag(b"ILDB");
    pub const ILDN: FourCC = tag(b"ILDN");
    pub const ISG1: FourCC = tag(b"ISG1");
    pub const OSG1: FourCC = tag(b"OSG1");
    pub const PSG1: FourCC = tag(b"PSG1");
    pub const SFI0: FourCC = tag(b"SFI0");
    pub const PSV0: FourCC = tag(b"PSV0");
    pub const RTS0: FourCC = tag(b"RTS0");
    pub const HASH: FourCC = tag(b"HASH");
}

impl fmt::Display for FourCC {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        let shown = self.0.map(|b| if b.is_ascii_graphic() { char::from(b) } else { '.' });
        shown.into_iter().try_for_each(|c| out.write_char(c))
    }
}

impl fmt::Debug for FourCC {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Part<'a> {
    pub data: &'a [u8],
    pub fourcc: FourCC,
    pub offset: usize,
}

#[derive(Debug, Clone)]
pub struct Container<'a> {
    pub raw: &'a [u8],
    pub size: usize,
    pub version: (u16, u16),
    pub digest: [u8; 16],
    pub parts: Vec<Part<'a>>,
}

impl<'a> Container<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, ShaderError> {
        let header = data.first_chunk::<HEADER_BYTES>().filter(|h| h.starts_with(&MAGIC)).ok_or(ShaderError::NotDxbc)?;
        let mut digest = [0; 16];
        digest.copy_from_slice(&header[DIGEST]);
        let half = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
        let version = (half(MAJOR_AT), half(MINOR_AT));
        let size = u32_at(data, SIZE_AT)? as usize;
        if !(HEADER_BYTES..=data.len()).contains(&size) {
            return Err(ShaderError::Malformed("container size disagrees with data"));
        }
        let raw = &data[..size];
        let count = u32_at(raw, COUNT_AT)?;
        if count > MOST_PARTS {
            return Err(ShaderError::Malformed("implausible part count"));
        }
        let mut parts = Vec::with_capacity(count as usize);
        for entry in 0..count as usize {
            let offset = u32_at(raw, HEADER_BYTES + 4 * entry)? as usize;
            parts.push(part_at(raw, offset)?);
        }
        Ok(Container { digest, version, size, parts, raw })
    }

    pub fn part(&self, fourcc: FourCC) -> Option<&Part<'a>> {
        self.parts.iter().find(|p| p.fourcc == fourcc)
    }
}

fn part_at(raw: &[u8], offset: usize) -> Result<Part<'_>, ShaderError> {
    let tag = raw
        .get(offset..)
        .and_then(<[u8]>::first_chunk::<4>)
        .ok_or(ShaderError::Malformed("part header out of bounds"))?;
    let len = u32_at(raw, offset + 4)? as usize;
    let data = raw[offset + PART_HEADER_BYTES..]
        .get(..len)
        .ok_or(ShaderError::Malformed("part data out of bounds"))?;
    Ok(Part { fourcc: FourCC(*tag), offset, data })
}

fn bytes_at<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N], ShaderError> {
    data.get(at..).and_then(<[u8]>::first_chunk::<N>).copied().ok_or(ShaderError::Malformed("truncated"))
}

pub(crate) fn u32_at(data: &[u8], at: usize) -> Result<u32, ShaderError> {
    bytes_at(data, at).map(u32::from_le_bytes)
}

pub(crate) fn u64_at(data: &[u8], at: usize) -> Result<u64, ShaderError> {
    bytes_at(data, at).map(u64::from_le_bytes)
}

pub(crate) fn assemble<'p, I>(parts: I) -> Vec<u8>
where
    I: Iterator<Item = (&'p [u8; 4], &'p [u8])> + Clone,
{
    let count = parts.clone().count();
    let table_end = HEADER_BYTES + 4 * count;
    let total = table_end + parts.clone().map(|(_, data)| PART_HEADER_BYTES + data.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(count as u32).to_le_bytes());
    let mut next = table_end;
    for (_, data) in parts.clone() {
        out.extend_from_slice(&(next as u32).to_le_bytes());
        next += PART_HEADER_BYTES + data.len();
    }
    for (tag, data) in parts {
        out.extend_from_slice(tag);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
    }
    debug_assert_eq!(out.len(), total);
    out
}

#[cfg(test)]
pub(crate) fn build(parts: &[(FourCC, &[u8])]) -> Vec<u8> {
    assemble(parts.iter().map(|(tag, data)| (&tag.0, *data)))
}

#[cfg(test)]
mod contract_tests;
