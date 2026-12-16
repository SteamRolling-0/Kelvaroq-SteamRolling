// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::{Container, FourCC};

const NAMED_INFO_SIZE: usize = 52;
const NAME_OFFSET_AT: usize = 48;

pub(super) fn entry_point<'c>(container: &Container<'c>) -> Option<&'c str> {
    name_in(container.part(FourCC::PSV0)?.data)
}

fn name_in(part: &[u8]) -> Option<&str> {
    let mut cursor = Cursor { rest: part };
    let info_size = cursor.dword()?;
    if info_size < NAMED_INFO_SIZE {
        return None;
    }
    let info = cursor.bytes(info_size)?;
    let name_at = Cursor {
        rest: &info[NAME_OFFSET_AT..],
    }
    .dword()?;
    let records = cursor.dword()?;
    if records > 0 {
        let record_size = cursor.dword()?;
        cursor.bytes(records.checked_mul(record_size)?)?;
    }
    let table_size = cursor.dword()?;
    let table = cursor.bytes(table_size)?;
    let text = table.get(name_at..)?;
    let end = text.iter().position(|&byte| byte == 0)?;
    let name = std::str::from_utf8(&text[..end]).ok()?;
    (!name.is_empty()).then_some(name)
}

struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn dword(&mut self) -> Option<usize> {
        let (word, rest) = self.rest.split_first_chunk::<4>()?;
        self.rest = rest;
        usize::try_from(u32::from_le_bytes(*word)).ok()
    }

    fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.rest.split_at_checked(count)?;
        self.rest = rest;
        Some(taken)
    }
}
