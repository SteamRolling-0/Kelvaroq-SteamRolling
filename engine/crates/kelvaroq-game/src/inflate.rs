// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use zlib_rs::{Inflate, InflateFlush, Status};

const WINDOW_BITS: u8 = 15;

const FIRST_RESERVE_PER_INPUT_BYTE: usize = 4;

const LEAST_FIRST_RESERVE: usize = 256;

pub fn exact(packed: &[u8], size: usize, zlib_header: bool) -> Option<Vec<u8>> {
    if packed.is_empty() {
        return None;
    }
    let ceiling = size.checked_add(1)?;
    let mut stream = Inflate::new(zlib_header, WINDOW_BITS);
    let mut out = Vec::new();
    let mut room = packed.len().saturating_mul(FIRST_RESERVE_PER_INPUT_BYTE).max(LEAST_FIRST_RESERVE).min(ceiling);
    loop {
        out.resize(room, 0);
        let (read_before, written_before) = (stream.total_in() as usize, stream.total_out() as usize);
        let status = stream.decompress(&packed[read_before..], &mut out[written_before..], InflateFlush::NoFlush).ok()?;
        let (read, written) = (stream.total_in() as usize, stream.total_out() as usize);
        if status == Status::StreamEnd {
            out.truncate(written);
            return (written == size).then_some(out);
        }
        if written == ceiling {
            return None;
        }
        let input_left = read < packed.len();
        let moved = read > read_before || written > written_before;
        if written == room && moved {
            room = room.saturating_mul(2).min(ceiling);
        } else if !(input_left && moved) {
            return None;
        }
    }
}
