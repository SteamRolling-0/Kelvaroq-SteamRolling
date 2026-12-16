// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::File;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tracing_subscriber::fmt::MakeWriter;

use super::PRECOMPILE_WARNINGS;

static WARNINGS_SEEN: AtomicU64 = AtomicU64::new(0);

pub fn precompile_lines() -> (u64, u64) {
    let seen = WARNINGS_SEEN.load(Ordering::Relaxed);
    let written = seen.min(PRECOMPILE_WARNINGS);
    (written, seen - written)
}

pub(super) struct Stream {
    file: Arc<File>,
    capped: bool,
}

impl Stream {
    pub(super) fn report(file: Arc<File>) -> Stream {
        Stream { file, capped: false }
    }

    pub(super) fn warnings(file: Arc<File>) -> Stream {
        Stream { file, capped: true }
    }
}

impl<'a> MakeWriter<'a> for Stream {
    type Writer = Redacted<'a>;

    fn make_writer(&'a self) -> Redacted<'a> {
        let open = !self.capped || WARNINGS_SEEN.fetch_add(1, Ordering::Relaxed) < PRECOMPILE_WARNINGS;
        Redacted { file: open.then_some(&*self.file) }
    }
}

pub(super) struct Redacted<'a> {
    file: Option<&'a File>,
}

impl Write for Redacted<'_> {
    fn write(&mut self, formatted: &[u8]) -> io::Result<usize> {
        if let Some(mut file) = self.file {
            let text = String::from_utf8_lossy(formatted);
            let _ = file.write_all(crate::privacy::scrub(&text).as_bytes());
        }
        Ok(formatted.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
