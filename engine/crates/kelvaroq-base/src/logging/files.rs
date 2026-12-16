// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

const APPDATA_FOLDER: &str = "Kelvaroq";

const EARLIER_RUNS: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RunLog {
    Session,
    Prepare,
    Precompile,
}

impl RunLog {
    fn file_name(self) -> &'static str {
        match self {
            RunLog::Session => "engine.log",
            RunLog::Prepare => "engine-prepare.log",
            RunLog::Precompile => "engine-precompile.log",
        }
    }
}

pub(super) struct Opened {
    pub(super) folder: PathBuf,
    pub(super) path: PathBuf,
    pub(super) file: File,
}

pub(super) fn open(kind: RunLog, fresh: bool) -> io::Result<Opened> {
    let folder = folder()?;
    if kind == RunLog::Session {
        shift_earlier_runs(&folder);
    }
    let path = folder.join(kind.file_name());
    if fresh {
        File::create(&path)?;
    }
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    Ok(Opened { folder, path, file })
}

fn folder() -> io::Result<PathBuf> {
    let folder = match std::env::var_os("KELVAROQ_LOG_DIR").filter(|named| !named.is_empty()) {
        Some(named) => PathBuf::from(named),
        None => match std::env::var_os("APPDATA") {
            Some(base) => PathBuf::from(base).join(APPDATA_FOLDER),
            None => return Err(io::Error::other("neither KELVAROQ_LOG_DIR nor APPDATA is set")),
        },
    };
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

fn run_file(folder: &Path, age: u32) -> PathBuf {
    match age {
        0 => folder.join(RunLog::Session.file_name()),
        _ => folder.join(format!("engine.{age}.log")),
    }
}

fn shift_earlier_runs(folder: &Path) {
    for age in (0..EARLIER_RUNS).rev() {
        let _ = fs::rename(run_file(folder, age), run_file(folder, age + 1));
    }
}
