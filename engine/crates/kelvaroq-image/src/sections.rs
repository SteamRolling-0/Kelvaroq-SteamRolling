// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use core::ops::Range;

use object::LittleEndian as LE;
use object::pe::ImageSectionHeader;

use crate::FileText as _;
use crate::scan::Scan;

#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub characteristics: u32,
    pub rva: u32,
    pub file_offset: u32,
    pub virtual_size: u32,
    pub file_size: u32,
}

impl Section {
    fn from_header(header: &ImageSectionHeader) -> Self {
        let (rva, virtual_size) = header.pe_address_range();
        Section {
            name: header.raw_name().to_text(),
            characteristics: header.characteristics.get(LE).0,
            rva,
            file_offset: header.pointer_to_raw_data.get(LE),
            virtual_size,
            file_size: header.size_of_raw_data.get(LE),
        }
    }

    fn file_backed_rvas(&self) -> Range<u64> {
        let length = if self.virtual_size == 0 {
            self.file_size
        } else {
            self.virtual_size.min(self.file_size)
        };
        let first = u64::from(self.rva);
        first..first + u64::from(length)
    }
}

impl Scan<'_> {
    pub(crate) fn sections(&self) -> Vec<Section> {
        let table = self.pe.section_table();
        table.iter().map(Section::from_header).collect()
    }
}

pub(crate) fn file_offset_of(sections: &[Section], rva: u32) -> Option<u32> {
    let wanted = u64::from(rva);
    sections.iter().find_map(|section| {
        let span = section.file_backed_rvas();
        if !span.contains(&wanted) {
            return None;
        }
        u32::try_from(u64::from(section.file_offset) + (wanted - span.start)).ok()
    })
}
