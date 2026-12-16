// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

pub(super) const STALE_FLOOR: u64 = 1 << 20;

const FILE_SHARE_DELETE: u32 = 4;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Compacted {
    Kept,
    Rewritten { from: u64, to: u64 },
}

pub(super) fn previous<'a>(text: &'a str, host: &str) -> Option<&'a str> {
    text.lines()
        .rev()
        .filter_map(|line| line.split_ascii_whitespace().nth(1))
        .find(|&context| context != host && super::is_name(context))
}

pub(super) fn kept_lines(text: &str, host: &str) -> (String, u64) {
    let previous = previous(text, host);
    let mut kept = String::with_capacity(text.len());
    let mut stale = 0;
    for line in text.split_inclusive('\n') {
        let context = line.split_ascii_whitespace().nth(1);
        if context.is_some_and(|c| c == host || Some(c) == previous) {
            kept.push_str(line);
            if !line.ends_with('\n') {
                kept.push('\n');
            }
        } else {
            stale += line.len() as u64;
        }
    }
    (kept, stale)
}

pub(super) fn worth(total: u64, stale: u64) -> bool {
    stale > 0 && (stale >= STALE_FLOOR || stale.saturating_mul(4) >= total)
}

pub(super) fn at_start(path: &Path, text: &str, host: &str) -> io::Result<Compacted> {
    let (kept, stale) = kept_lines(text, host);
    let total = text.len() as u64;
    if !worth(total, stale) {
        return Ok(Compacted::Kept);
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".compact.tmp");
    let beside = path.with_file_name(name);
    match replace(path, &beside, kept.as_bytes(), total) {
        Ok(()) => Ok(Compacted::Rewritten { from: total, to: kept.len() as u64 }),
        Err(e) => {
            let _ = std::fs::remove_file(&beside);
            Err(e)
        }
    }
}

fn replace(path: &Path, beside: &Path, kept: &[u8], read: u64) -> io::Result<()> {
    let mut file = File::create(beside)?;
    file.write_all(kept)?;
    file.sync_all()?;
    drop(file);
    let alone = OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).open(path)?;
    if alone.metadata()?.len() != read {
        return Err(io::Error::other("the journal grew since it was read"));
    }
    drop(alone);
    std::fs::rename(beside, path)
}
