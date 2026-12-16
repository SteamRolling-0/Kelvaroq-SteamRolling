// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    E_INVALID_DATA, HRESULT, OPT_MEMORY_SOURCE, Request, fail, find_fingerprint, on_unless_zero,
};
use std::sync::OnceLock;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var_os("KELVAROQ_DSTORAGE_ZLIB_DIAG").as_deref());
        tracing::info!(
            on,
            "storage stream diagnostics (KELVAROQ_DSTORAGE_ZLIB_DIAG)"
        );
        on
    })
}

pub(super) fn zero_reads_named() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var_os("KELVAROQ_ZERO_READ_REPORT").as_deref());
        tracing::info!(on, "damaged game file reports (KELVAROQ_ZERO_READ_REPORT)");
        on
    })
}

#[derive(Debug)]
pub(super) struct Failure {
    pub status: Result<zlib_rs::Status, zlib_rs::InflateError>,
    pub consumed: u64,
    pub written: usize,
}

impl Failure {
    #[cold]
    pub(super) fn report(self, request: &Request, source: &[u8]) -> HRESULT {
        if all_zero_file_source(zero_reads_named(), request.options, source) {
            kelvaroq_loader::report::note_zero_read();
            tracing::warn!(
                offset = request.offset,
                source_size = source.len(),
                "dstorage: a game file gave only zeros where compressed data should be: \
                 the game's files on this PC look damaged or incomplete"
            );
        }
        let Some(crc) = checksum(enabled(), request.options, source) else {
            return fail(request, E_INVALID_DATA, "zlib");
        };
        let file_size = find_fingerprint(request).map(|id| id.size);
        fail(
            request,
            E_INVALID_DATA,
            format_args!(
                "zlib status={:?} consumed={} written={} source_crc32={crc:08x} file_size={file_size:?}",
                self.status, self.consumed, self.written
            ),
        )
    }
}

fn checksum(on: bool, options: u64, source: &[u8]) -> Option<u32> {
    (on && options & OPT_MEMORY_SOURCE == 0 && source.len() <= 1 << 20)
        .then(|| zlib_rs::crc32::crc32(0, source))
}

fn all_zero_file_source(on: bool, options: u64, source: &[u8]) -> bool {
    on && options & OPT_MEMORY_SOURCE == 0 && !source.is_empty() && source.iter().all(|&b| b == 0)
}
