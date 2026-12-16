// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod bc6h;
mod bc7;
mod bits;
mod facts;
mod history;
mod lanes;
mod simple;
mod tables;

use std::fmt;

pub use tables::Tables;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub &'static str);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BCPack: ")?;
        f.write_str(self.0)
    }
}

impl std::error::Error for Error {}

const EPOCH_FILE: &str = include_str!("../bcpack-epoch.txt");

const OUTPUT_EPOCH: [u8; 32] = epoch_key(EPOCH_FILE);

const fn epoch_key(text: &str) -> [u8; 32] {
    let text = text.as_bytes();
    let mut start = 0;
    while start < text.len() {
        if text.len() - start >= 68
            && text[start] == b'k'
            && text[start + 1] == b'e'
            && text[start + 2] == b'y'
            && text[start + 3] == b' '
        {
            let mut key = [0u8; 32];
            let mut i = 0;
            while i < 64 {
                let c = text[start + 4 + i];
                let nibble = match c {
                    b'0'..=b'9' => c - b'0',
                    b'a'..=b'f' => c - b'a' + 10,
                    _ => panic!("the key of bcpack-epoch.txt is not 64 lowercase hex digits"),
                };
                key[i / 2] |= if i % 2 == 0 { nibble << 4 } else { nibble };
                i += 1;
            }
            return key;
        }
        while start < text.len() && text[start] != b'\n' {
            start += 1;
        }
        start += 1;
    }
    panic!("bcpack-epoch.txt has no key line")
}

const BUILTIN: &[u8] = include_bytes!("bcpack-tables.bin");

pub const TABLES_SIZE: usize = 77_982;

const _: () = assert!(BUILTIN.len() == TABLES_SIZE, "bcpack-tables.bin has the wrong size");

pub const IDENTITY: [&[u8]; 2] = [&OUTPUT_EPOCH, BUILTIN];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc6h,
    Bc7,
}

impl Format {
    fn from_number(bc: u8) -> Option<Format> {
        let at = facts::FORMAT_NUMBERS.iter().position(|&n| n == bc)?;
        Some([Format::Bc1, Format::Bc3, Format::Bc4, Format::Bc5, Format::Bc6h, Format::Bc7][at])
    }

    fn block_bytes(self) -> usize {
        match self {
            Format::Bc1 | Format::Bc4 => 8,
            _ => 16,
        }
    }

    fn blocks_in(self, len: usize) -> Option<usize> {
        let size = self.block_bytes();
        (len > 0 && len.is_multiple_of(size)).then_some(len / size)
    }

    fn lanes(self) -> &'static facts::LaneSet {
        &facts::LANE_SETS[self as usize]
    }
}

pub fn decode(bc: u8, src: &[u8], dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    if library_by_default() {
        return decode_library(bc, src, dst, tables);
    }
    decode_with(bc, src, dst, tables, fast_by_default())
}

pub fn library_by_default() -> bool {
    true
}

#[cfg(test)]
thread_local! {
    static LIBRARY_TRIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn decode_library(bc: u8, src: &[u8], dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    if let Some(library) = tables.library()
        && Format::from_number(bc).is_some()
    {
        #[cfg(test)]
        LIBRARY_TRIES.with(|count| count.set(count.get() + 1));
        if fast_bcpack::decode(bc, src, dst, library).is_ok() {
            return Ok(());
        }
    }
    decode_with(bc, src, dst, tables, false)
}

pub fn fast_by_default() -> bool {
    true
}

#[cfg(test)]
thread_local! {
    static FAST_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn decode_with(bc: u8, src: &[u8], dst: &mut [u8], tables: &Tables, fast: bool) -> Result<(), Error> {
    let format = Format::from_number(bc).ok_or(Error("unsupported BC format"))?;
    let blocks = format.blocks_in(dst.len()).ok_or(Error("destination is not a whole number of blocks"))?;
    if !fast {
        let records = lanes::unpack(format.lanes(), src, blocks, tables.models())?;
        return match format {
            Format::Bc6h => bc6h::rebuild(&records, dst, tables),
            Format::Bc7 => bc7::rebuild(&records, dst, tables),
            _ => {
                simple::rebuild(format, &records, dst, tables);
                Ok(())
            }
        };
    }
    #[cfg(test)]
    FAST_DECODES.with(|count| count.set(count.get() + 1));
    let records = lanes::unpack_fast(format.lanes(), src, blocks, tables.models())?;
    match format {
        Format::Bc6h => bc6h::rebuild_fast(&records, dst, tables, blocks),
        Format::Bc7 => bc7::rebuild_fast(&records, dst, tables, blocks),
        _ => {
            simple::rebuild_fast(format, &records, dst, tables, blocks);
            Ok(())
        }
    }
}
