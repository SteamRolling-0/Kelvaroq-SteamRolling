// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use object::{LittleEndian as LE, pe};

use crate::offsets::TLS64_ADDRESS_OF_CALLBACKS;
use crate::scan::Scan;
use crate::{ImageError, OrCorrupt as _};

const MAX_CALLBACKS: usize = 1024;

#[derive(Debug, Clone)]
pub struct Tls {
    pub directory_rva: u32,
    pub callback_rvas: Vec<u32>,
    pub callbacks_va: u64,
}

impl Scan<'_> {
    pub(crate) fn tls(&self) -> Result<Option<Tls>, ImageError> {
        self.pe
            .data_directory(pe::IMAGE_DIRECTORY_ENTRY_TLS)
            .map(|entry| self.tls_at(entry.virtual_address.get(LE)))
            .transpose()
    }

    fn tls_at(&self, directory_rva: u32) -> Result<Tls, ImageError> {
        let directory = self
            .data_at(directory_rva)
            .or_corrupt("TLS directory outside the sections")?;
        let field = directory
            .get(TLS64_ADDRESS_OF_CALLBACKS..)
            .and_then(|rest| rest.first_chunk::<8>())
            .or_corrupt("TLS directory truncated")?;
        let callbacks_va = u64::from_le_bytes(*field);
        let callback_rvas = match callbacks_va {
            0 => Vec::new(),
            array_va => self.callback_rvas(array_va)?,
        };
        Ok(Tls {
            directory_rva,
            callback_rvas,
            callbacks_va,
        })
    }

    fn callback_rvas(&self, array_va: u64) -> Result<Vec<u32>, ImageError> {
        let array = self
            .data_at(self.rva_of(array_va)?)
            .or_corrupt("TLS callbacks outside the sections")?;
        let (words, _) = array.as_chunks::<8>();
        words
            .iter()
            .take(MAX_CALLBACKS)
            .map(|word| u64::from_le_bytes(*word))
            .take_while(|&va| va != 0)
            .map(|va| self.rva_of(va))
            .collect()
    }

    fn rva_of(&self, va: u64) -> Result<u32, ImageError> {
        let base = self.image_base();
        u32::try_from(va.wrapping_sub(base))
            .ok()
            .filter(|_| va >= base)
            .or_corrupt("TLS address outside the image")
    }
}
