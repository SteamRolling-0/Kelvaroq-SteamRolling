// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use core::mem::{offset_of, size_of};

use object::pe;

const DOS_E_LFANEW: usize = offset_of!(pe::ImageDosHeader, e_lfanew);

const NT_FILE_HEADER: usize = offset_of!(pe::ImageNtHeaders64, file_header);

const NT_OPTIONAL_HEADER: usize = offset_of!(pe::ImageNtHeaders64, optional_header);

const OPT_NUMBER_OF_RVA_AND_SIZES: usize =
    offset_of!(pe::ImageOptionalHeader64, number_of_rva_and_sizes);

const OPT_DATA_DIRECTORIES: usize = size_of::<pe::ImageOptionalHeader64>();

pub const FILE_HEADER_CHARACTERISTICS: usize = offset_of!(pe::ImageFileHeader, characteristics);

pub const OPT_ADDRESS_OF_ENTRY_POINT: usize =
    offset_of!(pe::ImageOptionalHeader64, address_of_entry_point);

pub const OPT_CHECKSUM: usize = offset_of!(pe::ImageOptionalHeader64, check_sum);

pub const OPT_DLL_CHARACTERISTICS: usize =
    offset_of!(pe::ImageOptionalHeader64, dll_characteristics);

pub const DATA_DIRECTORY_SIZE: usize = size_of::<pe::ImageDataDirectory>();

pub const TLS64_ADDRESS_OF_CALLBACKS: usize =
    offset_of!(pe::ImageTlsDirectory64, address_of_call_backs);

pub mod dir {
    use object::pe;

    pub const IMPORT: usize = pe::IMAGE_DIRECTORY_ENTRY_IMPORT;
    pub const BASERELOC: usize = pe::IMAGE_DIRECTORY_ENTRY_BASERELOC;
    pub const BOUND_IMPORT: usize = pe::IMAGE_DIRECTORY_ENTRY_BOUND_IMPORT;
}

pub mod file_flags {
    use object::pe;

    pub const DLL: u16 = pe::IMAGE_FILE_DLL.0;
}

pub mod dll_flags {
    use object::pe;

    pub const HIGH_ENTROPY_VA: u16 = pe::IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA.0;
    pub const DYNAMIC_BASE: u16 = pe::IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE.0;
    pub const FORCE_INTEGRITY: u16 = pe::IMAGE_DLLCHARACTERISTICS_FORCE_INTEGRITY.0;
    pub const NX_COMPAT: u16 = pe::IMAGE_DLLCHARACTERISTICS_NX_COMPAT.0;
    pub const APPCONTAINER: u16 = pe::IMAGE_DLLCHARACTERISTICS_APPCONTAINER.0;
    pub const GUARD_CF: u16 = pe::IMAGE_DLLCHARACTERISTICS_GUARD_CF.0;
}

pub fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let word = bytes.get(offset..)?.first_chunk::<4>()?;
    Some(u32::from_le_bytes(*word))
}

fn past_signature_offset(image: &[u8], distance: usize) -> Option<usize> {
    let lfanew = usize::try_from(read_u32(image, DOS_E_LFANEW)?).ok()?;
    lfanew.checked_add(distance)
}

pub fn file_header_offset(image: &[u8]) -> Option<usize> {
    past_signature_offset(image, NT_FILE_HEADER)
}

pub fn optional_header_offset(image: &[u8]) -> Option<usize> {
    past_signature_offset(image, NT_OPTIONAL_HEADER)
}

pub fn data_directory_offset(image: &[u8], index: usize) -> Option<usize> {
    let optional = optional_header_offset(image)?;
    let declared = read_u32(image, optional.checked_add(OPT_NUMBER_OF_RVA_AND_SIZES)?)?;
    let entry = u32::try_from(index).ok().filter(|&entry| entry < declared)?;
    let into_table = usize::try_from(entry).ok()?.checked_mul(DATA_DIRECTORY_SIZE)?;
    optional.checked_add(OPT_DATA_DIRECTORIES)?.checked_add(into_table)
}
