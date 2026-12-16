// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt;
use core::mem::size_of;

use object::LittleEndian as LE;
use object::pe::{self, ImageNtHeaders64};
use object::read::pe::{
    DelayLoadDescriptorIterator, DelayLoadImportTable, Import, ImportDescriptorIterator,
    ImportTable, ImportThunkList, PeFile64,
};

use crate::scan::Scan;
use crate::{FileText as _, ImageError, OrCorrupt as _};

const SLOT_BYTES: u64 = size_of::<pe::ImageThunkData64>() as u64;

#[derive(Debug, Clone)]
pub struct ImportedDll {
    pub entries: Vec<ImportSlot>,
    pub dll: String,
}

#[derive(Debug, Clone)]
pub struct ImportSlot {
    pub iat_slot_rva: u32,
    pub symbol: ImportRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImportRef {
    Name { hint: u16, name: String },
    Ordinal(u16),
}

impl fmt::Display for ImportRef {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (mark, shown): (&str, &dyn fmt::Display) = match self {
            Self::Name { name, .. } => ("", name),
            Self::Ordinal(number) => ("#", number),
        };
        write!(out, "{mark}{shown}")
    }
}

impl From<Import<'_>> for ImportRef {
    fn from(decoded: Import<'_>) -> Self {
        match decoded {
            Import::Name(hint, name) => Self::Name {
                hint,
                name: name.to_text(),
            },
            Import::Ordinal(number) => Self::Ordinal(number),
        }
    }
}

struct Layout {
    name: u32,
    lookup: u32,
    iat: u32,
}

struct Wording {
    table: &'static str,
    descriptors: &'static str,
    descriptor: &'static str,
    dll_name: &'static str,
    thunks: &'static str,
}

trait ImportDirectory<'data>: Sized {
    type Descriptor: 'data;
    type Descriptors: Iterator<Item = object::read::Result<&'data Self::Descriptor>>;
    const WORDING: Wording;
    fn locate(file: &PeFile64<'data>) -> object::read::Result<Option<Self>>;
    fn walk(&self) -> object::read::Result<Self::Descriptors>;
    fn layout(descriptor: &Self::Descriptor) -> Layout;
    fn dll_name(&self, rva: u32) -> object::read::Result<&'data [u8]>;
    fn thunk_list(&self, rva: u32) -> object::read::Result<ImportThunkList<'data>>;
    fn decode(&self, thunk: pe::ImageThunkData64) -> object::read::Result<Import<'data>>;
}

impl<'data> ImportDirectory<'data> for ImportTable<'data> {
    type Descriptor = pe::ImageImportDescriptor;
    type Descriptors = ImportDescriptorIterator<'data>;
    const WORDING: Wording = Wording {
        table: "import table",
        descriptors: "import descriptors",
        descriptor: "import descriptor",
        dll_name: "import DLL name",
        thunks: "import thunks",
    };

    fn locate(file: &PeFile64<'data>) -> object::read::Result<Option<Self>> {
        file.import_table()
    }

    fn walk(&self) -> object::read::Result<Self::Descriptors> {
        self.descriptors()
    }

    fn layout(descriptor: &pe::ImageImportDescriptor) -> Layout {
        let iat = descriptor.first_thunk.get(LE);
        let original = descriptor.original_first_thunk.get(LE);
        Layout {
            name: descriptor.name.get(LE),
            lookup: if original != 0 { original } else { iat },
            iat,
        }
    }

    fn dll_name(&self, rva: u32) -> object::read::Result<&'data [u8]> {
        self.name(rva)
    }

    fn thunk_list(&self, rva: u32) -> object::read::Result<ImportThunkList<'data>> {
        self.thunks(rva)
    }

    fn decode(&self, thunk: pe::ImageThunkData64) -> object::read::Result<Import<'data>> {
        self.import::<ImageNtHeaders64>(thunk)
    }
}

impl<'data> ImportDirectory<'data> for DelayLoadImportTable<'data> {
    type Descriptor = pe::ImageDelayloadDescriptor;
    type Descriptors = DelayLoadDescriptorIterator<'data>;
    const WORDING: Wording = Wording {
        table: "delay-load import table",
        descriptors: "delay-load descriptors",
        descriptor: "delay-load descriptor",
        dll_name: "delay-load DLL name",
        thunks: "delay-load thunks",
    };

    fn locate(file: &PeFile64<'data>) -> object::read::Result<Option<Self>> {
        file.delay_load_import_table()
    }

    fn walk(&self) -> object::read::Result<Self::Descriptors> {
        self.descriptors()
    }

    fn layout(descriptor: &pe::ImageDelayloadDescriptor) -> Layout {
        Layout {
            name: descriptor.dll_name_rva.get(LE),
            lookup: descriptor.import_name_table_rva.get(LE),
            iat: descriptor.import_address_table_rva.get(LE),
        }
    }

    fn dll_name(&self, rva: u32) -> object::read::Result<&'data [u8]> {
        self.name(rva)
    }

    fn thunk_list(&self, rva: u32) -> object::read::Result<ImportThunkList<'data>> {
        self.thunks(rva)
    }

    fn decode(&self, thunk: pe::ImageThunkData64) -> object::read::Result<Import<'data>> {
        self.import::<ImageNtHeaders64>(thunk)
    }
}

impl<'data> Scan<'data> {
    pub(crate) fn imports(&self) -> Result<Vec<ImportedDll>, ImageError> {
        self.dlls_of::<ImportTable<'data>>()
    }

    pub(crate) fn delay_imports(&self) -> Result<Vec<ImportedDll>, ImageError> {
        self.dlls_of::<DelayLoadImportTable<'data>>()
    }

    fn dlls_of<T: ImportDirectory<'data>>(&self) -> Result<Vec<ImportedDll>, ImageError> {
        let wording = &T::WORDING;
        let table = match T::locate(&self.pe).or_corrupt(wording.table)? {
            Some(table) => table,
            None => return Ok(Vec::new()),
        };
        let slot_limit = u64::from(self.image_size());
        let mut dlls = Vec::new();
        for entry in table.walk().or_corrupt(wording.descriptors)? {
            let layout = T::layout(entry.or_corrupt(wording.descriptor)?);
            let dll = table.dll_name(layout.name).or_corrupt(wording.dll_name)?;
            let thunks = table.thunk_list(layout.lookup).or_corrupt(wording.thunks)?;
            dlls.push(ImportedDll {
                entries: fill_slots(&table, thunks, layout.iat, slot_limit)?,
                dll: dll.to_text(),
            });
        }
        Ok(dlls)
    }
}

fn fill_slots<'data, T: ImportDirectory<'data>>(
    table: &T,
    mut thunks: ImportThunkList<'data>,
    iat: u32,
    slot_limit: u64,
) -> Result<Vec<ImportSlot>, ImageError> {
    let decoded = core::iter::from_fn(|| thunks.next::<ImageNtHeaders64>().transpose());
    let slot_starts = (u64::from(iat)..).step_by(SLOT_BYTES as usize);
    decoded
        .zip(slot_starts)
        .map(|(thunk, start)| -> Result<ImportSlot, ImageError> {
            let import = table
                .decode(thunk.or_corrupt("import thunk")?)
                .or_corrupt("import symbol")?;
            let iat_slot_rva = u32::try_from(start)
                .ok()
                .filter(|_| start + SLOT_BYTES <= slot_limit)
                .or_corrupt("IAT slot outside the image")?;
            Ok(ImportSlot {
                iat_slot_rva,
                symbol: import.into(),
            })
        })
        .collect()
}
