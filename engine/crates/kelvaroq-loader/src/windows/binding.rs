// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::CString;

use anyhow::Result;
use kelvaroq_image::{ImportRef, ImportSlot, ImportedDll};
use windows_sys::Win32::System::LibraryLoader as loader;

use super::{LoadedImage, write_slot};
use crate::{ImportResolver, Provenance, Resolution, UnimplementedPolicy};

type TitleDll = (String, LoadedImage);
type BoundSlot = (u32, usize);

#[derive(Clone, Debug, Default)]
pub struct BindReport {
    pub missing: Vec<MissingImport>,
    pub title: usize,
    pub host: usize,
    pub hle: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MissingImport {
    pub symbol: String,
    pub dll: String,
}

impl BindReport {
    fn note(&mut self, library: &str, symbol: &ImportRef, answer: Resolution) -> Option<usize> {
        let (address, provenance) = match answer {
            Resolution::Found {
                address,
                provenance,
            } => (address, provenance),
            Resolution::Missing => {
                let symbol = symbol.to_string();
                self.missing.push(MissingImport {
                    symbol,
                    dll: library.to_owned(),
                });
                return None;
            }
        };
        match provenance {
            Provenance::Title => self.title += 1,
            Provenance::Host => self.host += 1,
            Provenance::Hle => self.hle += 1,
        }
        Some(address)
    }
}

#[derive(Clone, Copy)]
pub struct WithTitleDlls<'a> {
    pub dlls: &'a [TitleDll],
    pub inner: &'a (dyn ImportResolver + 'a),
}

impl ImportResolver for WithTitleDlls<'_> {
    fn resolve(&self, library: &str, wanted: &ImportRef) -> Resolution {
        match self.inner.resolve(library, wanted) {
            Resolution::Missing => self.title_export(library, wanted),
            found => found,
        }
    }
}

impl WithTitleDlls<'_> {
    fn title_export(&self, library: &str, wanted: &ImportRef) -> Resolution {
        let exporter = self
            .dlls
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(library));
        let Some(address) = exporter.and_then(|(_, image)| image.find_export(wanted)) else {
            return Resolution::Missing;
        };
        Resolution::Found {
            address,
            provenance: Provenance::Title,
        }
    }
}

impl LoadedImage {
    pub fn bind_imports(
        &self,
        providers: &dyn ImportResolver,
        on_missing: UnimplementedPolicy,
    ) -> Result<BindReport> {
        let mut report = BindReport::default();
        let tables = self.info.imports.iter().chain(&self.info.delay_imports);
        let mut answers: Vec<(u32, Option<usize>)> = Vec::new();
        for module in tables {
            for slot in &module.entries {
                let answer = providers.resolve(&module.dll, &slot.symbol);
                let address = report.note(&module.dll, &slot.symbol, answer);
                answers.push((slot.iat_slot_rva, address));
            }
        }
        let stubs = if report.missing.is_empty() {
            Vec::new()
        } else {
            crate::thunks::make_stubs(&report.missing, on_missing)?
        };
        let mut stubs = stubs.into_iter();
        for (rva, address) in answers {
            let Some(value) = address.or_else(|| stubs.next()) else {
                continue;
            };
            unsafe { write_slot(self.address(rva), value, rva) }?;
        }
        Ok(report)
    }

    pub fn bound_import(&self, library: &str, name: &str) -> Option<BoundSlot> {
        let rva = self.find_slot(library, name)?;
        let held = unsafe { (self.address(rva) as *const usize).read_volatile() };
        Some((rva, held))
    }

    pub fn hook_import(&self, library: &str, name: &str, hook: usize) -> Result<Option<usize>> {
        let Some((rva, held)) = self.bound_import(library, name) else {
            return Ok(None);
        };
        unsafe { write_slot(self.address(rva), hook, rva) }?;
        Ok(Some(held))
    }

    fn find_slot(&self, library: &str, name: &str) -> Option<u32> {
        let library = library.to_ascii_lowercase();
        let in_library = |dll: &&ImportedDll| dll.dll.to_ascii_lowercase().contains(&library);
        let named = |slot: &&ImportSlot| match &slot.symbol {
            ImportRef::Name { name: imported, .. } => imported.contains(name),
            ImportRef::Ordinal(_) => false,
        };
        let mut candidates = self.info.imports.iter().filter(in_library);
        let slot = candidates.find_map(|dll| dll.entries.iter().find(named))?;
        Some(slot.iat_slot_rva)
    }
}

impl LoadedImage {
    pub fn export(&self, symbol: &str) -> Option<usize> {
        let terminated = CString::new(symbol).ok()?;
        unsafe { self.proc_address(terminated.as_ptr().cast()) }
    }

    pub fn find_export(&self, wanted: &ImportRef) -> Option<usize> {
        let ordinal = match wanted {
            ImportRef::Name { name, .. } => return self.export(name),
            ImportRef::Ordinal(ordinal) => usize::from(*ordinal),
        };
        unsafe { self.proc_address(std::ptr::without_provenance(ordinal)) }
    }

    unsafe fn proc_address(&self, name: *const u8) -> Option<usize> {
        let found = unsafe { loader::GetProcAddress(self.base() as _, name) };
        found.map(|function| function as usize)
    }
}
