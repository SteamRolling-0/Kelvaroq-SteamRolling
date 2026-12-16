// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use object::read::pe::{ImageNtHeaders as _, ImageOptionalHeader as _, PeFile64};
use object::{FileKind, LittleEndian as LE, pe};

use crate::{ImageError, OrCorrupt as _};

pub(crate) struct Scan<'data> {
    pub(crate) pe: PeFile64<'data>,
    pub(crate) bytes: &'data [u8],
}

impl<'data> Scan<'data> {
    pub(crate) fn open(bytes: &'data [u8]) -> Result<Self, ImageError> {
        let kind = FileKind::parse(bytes).or_corrupt("unrecognised file")?;
        if kind != FileKind::Pe64 {
            return Err(ImageError::WrongKind(format!("{kind:?} file, not PE32+")));
        }
        let pe = PeFile64::parse(bytes).or_corrupt("PE32+ headers")?;
        let machine = pe.nt_headers().file_header().machine.get(LE);
        if machine != pe::IMAGE_FILE_MACHINE_AMD64 {
            let code = machine.0;
            return Err(ImageError::WrongKind(format!(
                "machine {code:#06x}, not x86-64"
            )));
        }
        Ok(Self { pe, bytes })
    }

    pub(crate) fn image_base(&self) -> u64 {
        self.pe.nt_headers().optional_header().image_base()
    }

    pub(crate) fn image_size(&self) -> u32 {
        self.pe.nt_headers().optional_header().size_of_image()
    }

    pub(crate) fn data_at(&self, rva: u32) -> Option<&'data [u8]> {
        self.pe.section_table().pe_data_at(self.bytes, rva)
    }

    pub(crate) fn has_directory(&self, index: usize) -> bool {
        self.pe
            .data_directory(index)
            .is_some_and(|entry| entry.size.get(LE) != 0)
    }
}
