// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod files;
mod precompile;
mod session;
mod subscriber;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

pub use precompile::precompile_lines;
pub use session::{append, flush, go_on, hold_back, recent_lines};

use files::RunLog;
use subscriber::Output;

pub const PRECOMPILE: &str = "kelvaroq::precompile";

pub const PRECOMPILE_WARNINGS: u64 = 2000;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

static TITLE_RUN: AtomicBool = AtomicBool::new(false);

pub fn init() {
    subscriber::install(Output::Stderr);
}

pub fn init_session() -> io::Result<PathBuf> {
    start_file(RunLog::Session, false)
}

pub fn init_prepare(fresh: bool) -> io::Result<PathBuf> {
    start_file(RunLog::Prepare, fresh)
}

pub fn init_precompile(fresh: bool) -> io::Result<PathBuf> {
    start_file(RunLog::Precompile, fresh)
}

pub fn log_dir() -> Option<&'static Path> {
    FOLDER.get().map(PathBuf::as_path)
}

pub fn title_log_dir() -> Option<&'static Path> {
    log_dir().filter(|_| TITLE_RUN.load(Ordering::Relaxed))
}

fn start_file(kind: RunLog, fresh: bool) -> io::Result<PathBuf> {
    crate::privacy::redact_user();
    let opened = match files::open(kind, fresh) {
        Ok(opened) => opened,
        Err(error) => {
            subscriber::install(Output::Stderr);
            return Err(error);
        }
    };
    let output = match kind {
        RunLog::Precompile => Output::Precompile(opened.file),
        RunLog::Session | RunLog::Prepare => {
            session::attach(opened.file);
            TITLE_RUN.store(kind == RunLog::Session, Ordering::Relaxed);
            let _ = FOLDER.set(opened.folder);
            Output::Session
        }
    };
    subscriber::install(output);
    Ok(opened.path)
}
