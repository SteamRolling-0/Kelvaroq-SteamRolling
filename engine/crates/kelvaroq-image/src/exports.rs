// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use object::read::pe::ExportTarget;

use crate::scan::Scan;
use crate::{FileText as _, ImageError, ImportRef, OrCorrupt as _};

#[derive(Debug, Clone)]
pub struct Export {
    pub ordinal: u16,
    pub name: Option<String>,
    pub forward: Option<String>,
    pub rva: Option<u32>,
}

impl Export {
    fn from_entry(entry: &object::read::pe::Export<'_>) -> Option<Self> {
        let forward_to = |dll: &[u8], target: ImportRef| format!("{}.{target}", dll.to_text());
        let (rva, forward) = match entry.target {
            ExportTarget::Address(0) => return None,
            ExportTarget::Address(rva) => (Some(rva), None),
            ExportTarget::ForwardByName(dll, name) => {
                let target = ImportRef::Name {
                    hint: 0,
                    name: name.to_text(),
                };
                (None, Some(forward_to(dll, target)))
            }
            ExportTarget::ForwardByOrdinal(dll, ordinal) => {
                (None, Some(forward_to(dll, ImportRef::Ordinal(ordinal.0))))
            }
        };
        Some(Export {
            ordinal: entry.ordinal.0,
            name: entry.name.map(|name| name.to_text()),
            forward,
            rva,
        })
    }
}

impl Scan<'_> {
    pub(crate) fn exports(&self) -> Result<Vec<Export>, ImageError> {
        let Some(table) = self.pe.export_table().or_corrupt("export table")? else {
            return Ok(Vec::new());
        };
        let entries = table.exports().or_corrupt("exports")?;
        Ok(entries.iter().filter_map(Export::from_entry).collect())
    }
}
