// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod exports;
mod image;
pub mod import_lib;
mod imports;
pub mod offsets;
mod pdb;
mod scan;
mod sections;
mod tls;

pub use exports::Export;
pub use image::Image;
pub use imports::{ImportRef, ImportSlot, ImportedDll};
pub use pdb::PdbId;
pub use sections::Section;
pub use tls::Tls;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("corrupt file: {0}")]
    Corrupt(String),
    #[error("wrong kind of file: {0}")]
    WrongKind(String),
}

trait OrCorrupt<T> {
    fn or_corrupt(self, what: &str) -> Result<T, ImageError>;
}

impl<T> OrCorrupt<T> for object::read::Result<T> {
    fn or_corrupt(self, what: &str) -> Result<T, ImageError> {
        self.map_err(|err| ImageError::Corrupt(format!("{what}: {err}")))
    }
}

impl<T> OrCorrupt<T> for Option<T> {
    fn or_corrupt(self, what: &str) -> Result<T, ImageError> {
        self.ok_or_else(|| ImageError::Corrupt(what.to_owned()))
    }
}

trait FileText {
    fn to_text(&self) -> String;
}

impl FileText for [u8] {
    fn to_text(&self) -> String {
        String::from_utf8_lossy(self).into_owned()
    }
}
