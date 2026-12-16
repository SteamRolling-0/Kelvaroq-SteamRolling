// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use object::Object as _;

use crate::scan::Scan;
use crate::{FileText as _, ImageError, OrCorrupt as _};

#[derive(Debug, Clone)]
pub struct PdbId {
    pub age: u32,
    pub guid: [u8; 16],
    pub pdb_path: String,
}

impl PdbId {
    pub fn symbol_key(&self) -> String {
        let [d1a, d1b, d1c, d1d, d2a, d2b, d3a, d3b, data4 @ ..] = self.guid;
        let data1 = u32::from_le_bytes([d1a, d1b, d1c, d1d]);
        let data2 = u16::from_le_bytes([d2a, d2b]);
        let data3 = u16::from_le_bytes([d3a, d3b]);
        let data4_hex: String = data4.iter().map(|byte| format!("{byte:02X}")).collect();
        format!("{data1:08X}{data2:04X}{data3:04X}{data4_hex}{:X}", self.age)
    }
}

impl Scan<'_> {
    pub(crate) fn codeview(&self) -> Result<Option<PdbId>, ImageError> {
        let record = self.pe.pdb_info().or_corrupt("CodeView record")?;
        Ok(record.map(|view| PdbId {
            age: view.age(),
            guid: view.guid(),
            pdb_path: view.path().to_text(),
        }))
    }
}
