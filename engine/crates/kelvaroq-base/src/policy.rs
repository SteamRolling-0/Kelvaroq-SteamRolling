// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const SOURCE_TREE_MARKER: &str = ".kelvaroq-root";

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error(
        "refusing to use {} for game-derived data: it is inside the kelvaroq source tree ({}). \
         Keep game files, caches and outputs outside the repository",
        .path.display(),
        .root.display()
    )]
    InsideRepo { path: PathBuf, root: PathBuf },
    #[error("cannot resolve {}: {source}", .path.display())]
    Io { path: PathBuf, source: io::Error },
}

pub fn ensure_outside_repo(path: &Path) -> Result<(), PolicyError> {
    match tree_root(path) {
        Ok(None) => Ok(()),
        Ok(Some(root)) => Err(PolicyError::InsideRepo { path: path.to_path_buf(), root }),
        Err(source) => Err(PolicyError::Io { path: path.to_path_buf(), source }),
    }
}

fn tree_root(path: &Path) -> io::Result<Option<PathBuf>> {
    let absolute =
        if path.is_absolute() { Cow::Borrowed(path) } else { Cow::Owned(std::env::current_dir()?.join(path)) };
    let existing = deepest_existing(&absolute)?;
    Ok(existing.ancestors().find(|folder| holds_marker(folder)).map(Path::to_path_buf))
}

fn deepest_existing(absolute: &Path) -> io::Result<PathBuf> {
    let mut part = absolute;
    loop {
        let error = match fs::canonicalize(part) {
            Ok(resolved) => return Ok(resolved),
            Err(error) => error,
        };
        match (part.file_name(), part.parent()) {
            (Some(_), Some(parent)) => part = parent,
            _ => return Err(error),
        }
    }
}

fn holds_marker(folder: &Path) -> bool {
    folder.join(SOURCE_TREE_MARKER).is_file()
}
