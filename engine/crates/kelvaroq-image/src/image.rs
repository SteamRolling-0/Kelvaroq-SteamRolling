// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use object::read::pe::{ImageNtHeaders as _, ImageOptionalHeader as _};
use object::{LittleEndian as LE, pe};

use crate::scan::Scan;
use crate::sections::file_offset_of;
use crate::{Export, ImageError, ImportedDll, PdbId, Section, Tls};

#[derive(Debug, Clone)]
pub struct Image {
    pub image_base: u64,
    pub entry_rva: u32,
    pub size_of_image: u32,
    pub stack_commit: u64,
    pub stack_reserve: u64,
    pub machine: u16,
    pub timestamp: u32,
    pub characteristics: u16,
    pub dll_characteristics: u16,
    pub subsystem: u16,
    pub sections: Vec<Section>,
    pub tls: Option<Tls>,
    pub imports: Vec<ImportedDll>,
    pub exports: Vec<Export>,
    pub delay_imports: Vec<ImportedDll>,
    pub codeview: Option<PdbId>,
    pub has_exception_table: bool,
    pub has_relocations: bool,
    pub has_load_config: bool,
}

impl Image {
    pub fn parse(bytes: &[u8]) -> Result<Image, ImageError> {
        let scan = Scan::open(bytes)?;
        let nt = scan.pe.nt_headers();
        let (coff, optional) = (nt.file_header(), nt.optional_header());
        let characteristics = coff.characteristics.get(LE).0;
        let sections = scan.sections();
        let tls = scan.tls()?;
        let imports = scan.imports()?;
        let exports = scan.exports()?;
        let delay_imports = scan.delay_imports()?;
        let codeview = scan.codeview()?;
        let relocations_kept = characteristics & pe::IMAGE_FILE_RELOCS_STRIPPED.0 == 0;
        Ok(Image {
            image_base: optional.image_base(),
            entry_rva: optional.address_of_entry_point(),
            size_of_image: optional.size_of_image(),
            stack_commit: optional.size_of_stack_commit(),
            stack_reserve: optional.size_of_stack_reserve(),
            machine: coff.machine.get(LE).0,
            timestamp: coff.time_date_stamp.get(LE),
            characteristics,
            dll_characteristics: optional.dll_characteristics().0,
            subsystem: optional.subsystem().0,
            sections,
            tls,
            imports,
            exports,
            delay_imports,
            codeview,
            has_exception_table: scan.has_directory(pe::IMAGE_DIRECTORY_ENTRY_EXCEPTION),
            has_relocations: relocations_kept
                && scan.has_directory(pe::IMAGE_DIRECTORY_ENTRY_BASERELOC),
            has_load_config: scan.has_directory(pe::IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG),
        })
    }

    pub fn subsystem_name(&self) -> &'static str {
        match pe::Subsystem(self.subsystem) {
            pe::IMAGE_SUBSYSTEM_WINDOWS_GUI => "windows-gui",
            pe::IMAGE_SUBSYSTEM_WINDOWS_CUI => "windows-cui",
            pe::IMAGE_SUBSYSTEM_XBOX => "xbox",
            pe::IMAGE_SUBSYSTEM_XBOX_CODE_CATALOG => "xbox-code-catalog",
            _ => "other",
        }
    }

    pub fn is_dll(&self) -> bool {
        self.characteristics & pe::IMAGE_FILE_DLL.0 != 0
    }

    pub fn import_count(&self) -> usize {
        self.imports.iter().flat_map(|dll| &dll.entries).count()
    }

    pub fn rva_to_file_offset(&self, rva: u32) -> Option<u32> {
        file_offset_of(&self.sections, rva)
    }
}
