// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_image::offsets::{self, dir, dll_flags, file_flags};

const FILE_PREFIX: &str = "kelvaroq-image-";
const HASH_DIGITS: usize = 16;
const IMPORT_DESCRIPTOR_LEN: u32 = 20;
const RELOCATION_BLOCK_HEADER: usize = 8;
const REL_DIR64: u16 = 10;

#[derive(Debug, Clone)]
pub struct PreparedImage {
    pub info: kelvaroq_image::Image,
    pub bytes: Vec<u8>,
    pub original_hash: blake3::Hash,
}

impl PreparedImage {
    pub fn file_name(&self) -> String {
        let hex = self.original_hash.to_hex();
        format!("{FILE_PREFIX}{}.dll", &hex[..HASH_DIGITS])
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    #[error(transparent)]
    Pe(#[from] kelvaroq_image::ImageError),
    #[error("cannot patch image: {0}")]
    Patch(&'static str),
}

pub fn prepare(original: &[u8]) -> Result<PreparedImage, PrepareError> {
    let info = kelvaroq_image::Image::parse(original)?;
    let mut copy = Patcher { bytes: original.to_vec() };
    copy.make_inert_dll(original, &info)?;
    copy.hide_imports(original, &info)?;
    if let Some(tls) = info.tls.as_ref().filter(|t| t.callbacks_va != 0) {
        copy.drop_tls_callbacks(original, &info, tls.directory_rva)?;
    }
    Ok(PreparedImage { info, bytes: copy.bytes, original_hash: blake3::hash(original) })
}

impl Patcher {
    fn make_inert_dll(&mut self, file: &[u8], info: &kelvaroq_image::Image) -> Result<(), PrepareError> {
        let header = offsets::file_header_offset(file).ok_or(PrepareError::Patch("no file header"))?;
        self.put_u16(header + offsets::FILE_HEADER_CHARACTERISTICS, info.characteristics | file_flags::DLL)?;
        let optional = offsets::optional_header_offset(file).ok_or(PrepareError::Patch("no optional header"))?;
        self.put_u32(optional + offsets::OPT_ADDRESS_OF_ENTRY_POINT, 0)?;
        self.put_u32(optional + offsets::OPT_CHECKSUM, 0)?;
        let checks = info.dll_characteristics & !dll_flags::FORCE_INTEGRITY;
        self.put_u16(optional + offsets::OPT_DLL_CHARACTERISTICS, checks)
    }

    fn hide_imports(&mut self, file: &[u8], info: &kelvaroq_image::Image) -> Result<(), PrepareError> {
        if let Some(entry) = offsets::data_directory_offset(file, dir::IMPORT) {
            let first = offsets::read_u32(file, entry).ok_or(PrepareError::Patch("no import RVA"))?;
            if first != 0 {
                let skipped = u32::try_from(info.imports.len()).ok().and_then(|n| n.checked_mul(IMPORT_DESCRIPTOR_LEN));
                let terminator =
                    skipped.and_then(|skip| first.checked_add(skip)).ok_or(PrepareError::Patch("import terminator RVA overflow"))?;
                self.put_u32(entry, terminator)?;
                self.put_u32(entry + 4, IMPORT_DESCRIPTOR_LEN)?;
            }
        }
        match offsets::data_directory_offset(file, dir::BOUND_IMPORT) {
            Some(entry) => self.put_zeroes(entry, offsets::DATA_DIRECTORY_SIZE),
            None => Ok(()),
        }
    }

    fn drop_tls_callbacks(&mut self, file: &[u8], info: &kelvaroq_image::Image, directory: u32) -> Result<(), PrepareError> {
        let Some(at) = info.rva_to_file_offset(directory) else {
            return Err(PrepareError::Patch("TLS directory is not file-backed"));
        };
        self.put_zeroes(at as usize + offsets::TLS64_ADDRESS_OF_CALLBACKS, 8)?;
        let field = directory.wrapping_add(offsets::TLS64_ADDRESS_OF_CALLBACKS as u32);
        let table = relocation_table(file, info).unwrap_or_default();
        dir64_entries_aimed_at(file, table, field).try_for_each(|entry| self.put_u16(entry, 0))
    }
}

struct Patcher {
    bytes: Vec<u8>,
}

impl Patcher {
    fn put(&mut self, at: usize, value: &[u8]) -> Result<(), PrepareError> {
        let place = at
            .checked_add(value.len())
            .and_then(|end| self.bytes.get_mut(at..end))
            .ok_or(PrepareError::Patch("header field outside of file"))?;
        place.copy_from_slice(value);
        Ok(())
    }

    fn put_u16(&mut self, at: usize, value: u16) -> Result<(), PrepareError> {
        self.put(at, &value.to_le_bytes())
    }

    fn put_u32(&mut self, at: usize, value: u32) -> Result<(), PrepareError> {
        self.put(at, &value.to_le_bytes())
    }

    fn put_zeroes(&mut self, at: usize, len: usize) -> Result<(), PrepareError> {
        self.put(at, &[0; 8][..len])
    }
}

fn relocation_table(file: &[u8], info: &kelvaroq_image::Image) -> Option<std::ops::Range<usize>> {
    let entry = offsets::data_directory_offset(file, dir::BASERELOC)?;
    let (rva, size) = (offsets::read_u32(file, entry)?, offsets::read_u32(file, entry + 4)?);
    let start = info.rva_to_file_offset(rva).filter(|_| size != 0)? as usize;
    Some(start..start.saturating_add(size as usize).min(file.len()))
}

fn dir64_entries_aimed_at(file: &[u8], table: std::ops::Range<usize>, field: u32) -> impl Iterator<Item = usize> {
    let mut rest = file.get(table.clone()).unwrap_or_default();
    let mut offset = table.start;
    let blocks = std::iter::from_fn(move || {
        let (header, _) = rest.split_first_chunk::<RELOCATION_BLOCK_HEADER>()?;
        let page = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if !(RELOCATION_BLOCK_HEADER..=rest.len()).contains(&len) {
            return None;
        }
        let entries = (offset + RELOCATION_BLOCK_HEADER, page, &rest[RELOCATION_BLOCK_HEADER..len]);
        rest = &rest[len..];
        offset += len;
        Some(entries)
    });
    blocks.flat_map(move |(first, page, entries)| {
        entries.chunks_exact(2).enumerate().filter_map(move |(k, pair)| {
            let word = u16::from_le_bytes([pair[0], pair[1]]);
            let hits = word >> 12 == REL_DIR64 && page.wrapping_add(u32::from(word & 0x0FFF)) == field;
            hits.then_some(first + 2 * k)
        })
    })
}
