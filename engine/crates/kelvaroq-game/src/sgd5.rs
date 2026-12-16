// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use memchr::memmem;

pub const SGD5_SIGNATURE: &[u8; 4] = b"SGD5";

const MARKER: [u8; 4] = 0x000D_DCE7u32.to_le_bytes();

pub fn find_records(file: &[u8]) -> impl Iterator<Item = ShaderRecord<'_>> {
    memmem::find_iter(file, &MARKER).filter_map(move |at| ShaderRecord::around(file, at))
}

pub fn has_sgd5_signature(file: &[u8]) -> bool {
    memmem::find(file, SGD5_SIGNATURE).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShaderRecord<'a> {
    pub offset: usize,
    pub name: Option<&'a str>,
    pub kind: u8,
    stream: &'a [u8],
    declared_len: u32,
}

impl<'a> ShaderRecord<'a> {
    const LARGEST_DECLARED: u32 = 64 << 20;

    const MARKER_TO_STREAM: usize = 12;

    const BEFORE_MARKER: usize = 6;

    fn around(file: &'a [u8], at: usize) -> Option<Self> {
        let nul = at.checked_sub(Self::BEFORE_MARKER)?;
        let n = le_u32(file, at - 4)?;
        let copies_agree = le_u32(file, at + 4)? == n;
        let declared_len = le_u32(file, at + 8)?;
        let n = n as usize;
        if !copies_agree || n < Self::MARKER_TO_STREAM || declared_len > Self::LARGEST_DECLARED {
            return None;
        }
        let stream = file.get(at + Self::MARKER_TO_STREAM..at.checked_add(n)?)?;
        Some(Self { offset: at, name: name_ending_at(file, nul), kind: file[nul + 1], stream, declared_len })
    }

    pub fn inflate_container(&self) -> Option<Vec<u8>> {
        crate::inflate::exact(self.stream, self.declared_len as usize, false)
    }
}

fn le_u32(file: &[u8], at: usize) -> Option<u32> {
    file.get(at..)?.first_chunk::<4>().map(|bytes| u32::from_le_bytes(*bytes))
}

fn is_printable(byte: u8) -> bool {
    (0x21..=0x7E).contains(&byte)
}

fn name_ending_at(file: &[u8], nul: usize) -> Option<&str> {
    if file[nul] != 0 {
        return None;
    }
    let reach = nul.saturating_sub(usize::from(u8::MAX));
    let first = (reach..nul).rev().find(|&i| !is_printable(file[i])).unwrap_or(reach);
    let length_at = (first..nul).find(|&i| usize::from(file[i]) == nul - i)?;
    std::str::from_utf8(&file[length_at + 1..nul]).ok()
}
