// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const SWITCH: &str = "KELVAROQ_STORE_CLEAN";

pub const LOG_LIMIT: u64 = 8 << 20;

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_for(std::env::var_os(SWITCH).as_deref()))
}

pub fn on_for(set: Option<&OsStr>) -> bool {
    set.is_none_or(|v| v.as_encoded_bytes() != b"0")
}

pub fn kept_name(path: &Path) -> PathBuf {
    let mut name = path.file_stem().unwrap_or_default().to_os_string();
    name.push(".1");
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

pub fn rotate(path: &Path, limit: u64) -> io::Result<bool> {
    let len = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if len <= limit {
        return Ok(false);
    }
    std::fs::rename(path, kept_name(path))?;
    Ok(true)
}

pub fn start_log(path: &Path, on: bool) -> bool {
    on && rotate(path, LOG_LIMIT).unwrap_or(false)
}
