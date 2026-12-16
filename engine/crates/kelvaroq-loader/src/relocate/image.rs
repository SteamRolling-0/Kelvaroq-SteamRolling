// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const PE32_PLUS: u16 = 0x20B;
const EXECUTES: u32 = 0x2000_0000;
const EXCEPTION_DIRECTORY: u32 = 3;
const RELOCATION_DIRECTORY: u32 = 5;
const DIR64: u16 = 10;
const LAST_HEADER_START: u32 = 0x1000 - 0x108;

#[derive(Clone, Copy, Debug)]
pub(super) struct Section {
    pub start: u32,
    pub end: u32,
}

pub(super) struct Mapped {
    pub base: usize,
    pub size: u32,
    pub sections: Vec<Section>,
    pub functions: Vec<(u32, u32)>,
    optional: u32,
    directories: u32,
}

fn le<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk::<N>().copied()
}

impl Mapped {
    /// # Safety
    /// `base` is readable for 0x40 bytes, and is a mapped image when it starts with `MZ`.
    pub unsafe fn read(base: usize) -> Option<Mapped> {
        let dos = unsafe { std::slice::from_raw_parts(base as *const u8, 0x40) };
        if !dos.starts_with(b"MZ") {
            return None;
        }
        let page = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
        let header = le(page, 0x3C).map(u32::from_le_bytes).filter(|&at| at <= LAST_HEADER_START)? as usize;
        let optional = header + 24;
        let signed = le::<4>(page, header) == Some(*b"PE\0\0");
        if !signed || le(page, optional).map(u16::from_le_bytes) != Some(PE32_PLUS) {
            return None;
        }
        let half = |at: usize| le(page, at).map(u16::from_le_bytes);
        let word = |at: usize| le(page, at).map(u32::from_le_bytes);
        let mut mapped = Mapped {
            base,
            size: word(optional + 56)?,
            sections: Vec::new(),
            functions: Vec::new(),
            optional: optional as u32,
            directories: word(optional + 108)?,
        };
        let table = (optional + usize::from(half(header + 20)?)) as u32;
        let rows = 0..u32::from(half(header + 6)?);
        mapped.sections = rows
            .map_while(|k| Some((table + 40 * k, mapped.u32(table + 40 * k + 36)?)))
            .filter(|&(_, flags)| flags & EXECUTES != 0)
            .filter_map(|(row, _)| {
                let (length, start) = (mapped.u32(row + 8).unwrap_or(0), mapped.u32(row + 12).unwrap_or(0));
                let end = start.saturating_add(length).min(mapped.size);
                (start < end).then_some(Section { start, end })
            })
            .collect();
        mapped.functions = mapped.function_table();
        Some(mapped)
    }

    pub fn u32(&self, rva: u32) -> Option<u32> {
        le(self.bytes(rva, rva.checked_add(4)?), 0).map(u32::from_le_bytes)
    }

    pub fn u64(&self, rva: u32) -> Option<u64> {
        le(self.bytes(rva, rva.checked_add(8)?), 0).map(u64::from_le_bytes)
    }

    pub fn bytes(&self, start: u32, end: u32) -> &[u8] {
        let end = end.min(self.size);
        if start >= end {
            return &[];
        }
        unsafe { std::slice::from_raw_parts((self.base + start as usize) as *const u8, (end - start) as usize) }
    }

    fn directory(&self, index: u32) -> Option<(u32, u32)> {
        if index >= self.directories {
            return None;
        }
        let entry = self.optional + 112 + 8 * index;
        let (rva, size) = (self.u32(entry)?, self.u32(entry + 4)?);
        (rva != 0 && size != 0).then_some((rva, size))
    }

    fn function_table(&self) -> Vec<(u32, u32)> {
        let Some((rva, size)) = self.directory(EXCEPTION_DIRECTORY) else { return Vec::new() };
        let mut functions: Vec<(u32, u32)> = (0..size / 12)
            .map_while(|k| Some((self.u32(rva + 12 * k)?, self.u32(rva + 12 * k + 4)?)))
            .filter(|(start, end)| start < end)
            .collect();
        functions.sort_unstable();
        functions
    }

    pub fn pointer_sites(&self) -> Vec<u32> {
        let mut sites = Vec::new();
        let Some((rva, size)) = self.directory(RELOCATION_DIRECTORY) else { return sites };
        let table = self.bytes(rva, rva.saturating_add(size));
        let mut rest = table;
        while let [p0, p1, p2, p3, l0, l1, l2, l3, ..] = *rest {
            let page = u32::from_le_bytes([p0, p1, p2, p3]);
            let len = u32::from_le_bytes([l0, l1, l2, l3]) as usize;
            if len < 8 || len > rest.len() {
                break;
            }
            for entry in rest[8..len].chunks_exact(2) {
                let entry = u16::from_le_bytes([entry[0], entry[1]]);
                if entry >> 12 == DIR64 {
                    sites.push(page.wrapping_add(u32::from(entry & 0x0FFF)));
                }
            }
            rest = &rest[len..];
        }
        sites
    }

    pub fn region_of(&self, rva: u32, section: Section) -> (u32, u32) {
        let after = self.functions.partition_point(|f| f.0 <= rva);
        let before = after.checked_sub(1).map(|k| self.functions[k]);
        if let Some((start, end)) = before
            && rva < end
        {
            return (start, end.min(self.size));
        }
        let start = before.map_or(section.start, |f| f.1.max(section.start));
        let end = self.functions.get(after).map_or(section.end, |f| f.0.min(section.end));
        (start, end)
    }

    pub fn function_at(&self, rva: u32) -> FunctionAt {
        let after = self.functions.partition_point(|f| f.0 <= rva);
        let next = self.functions.get(after).map(|f| f.0);
        match after.checked_sub(1).map(|k| self.functions[k]) {
            Some((start, end)) if start == rva => FunctionAt::Listed(end),
            Some((_, end)) if rva < end => FunctionAt::Inside,
            _ => FunctionAt::Unlisted { next },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FunctionAt {
    Listed(u32),
    Inside,
    Unlisted { next: Option<u32> },
}
