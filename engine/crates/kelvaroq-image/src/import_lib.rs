// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;

use object::read::archive::ArchiveFile;
use object::read::coff::{ImportFile, ImportName, ImportType};

use crate::{FileText as _, ImageError, ImportRef, OrCorrupt as _};

#[derive(Debug, Default)]
pub struct ImportLib {
    pub other_members: usize,
    pub imports: Vec<LibEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LibEntry {
    pub dll: String,
    pub export: ImportRef,
    pub kind: LibEntryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LibEntryKind {
    Code,
    Data,
    Const,
}

impl ImportLib {
    pub fn parse(bytes: &[u8]) -> Result<ImportLib, ImageError> {
        let archive = ArchiveFile::parse(bytes).or_corrupt("archive")?;
        let mut declared = BTreeSet::new();
        let mut other_members = 0;
        for member in archive.members() {
            let data = member
                .or_corrupt("archive member")?
                .data(bytes)
                .or_corrupt("archive member data")?;
            match ImportFile::parse(data) {
                Ok(short) => {
                    declared.insert(declaration_of(&short));
                }
                Err(_) => other_members += 1,
            }
        }
        Ok(ImportLib {
            other_members,
            imports: declared.into_iter().collect(),
        })
    }
}

fn declaration_of(short: &ImportFile<'_>) -> LibEntry {
    let export = match short.import() {
        ImportName::Name(name) => ImportRef::Name {
            hint: 0,
            name: name.to_text(),
        },
        ImportName::Ordinal(number) => ImportRef::Ordinal(number),
    };
    let kind = match short.import_type() {
        ImportType::Code => LibEntryKind::Code,
        ImportType::Data => LibEntryKind::Data,
        ImportType::Const => LibEntryKind::Const,
    };
    LibEntry {
        dll: short.dll().to_text(),
        export,
        kind,
    }
}
