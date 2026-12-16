// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt;

pub(crate) const ROOM: usize = 255;

pub(crate) fn with_text<R>(words: fmt::Arguments<'_>, send: impl FnOnce(&str) -> R) -> R {
    if let Some(literal) = words.as_str() {
        return send(fitting_head(literal, ROOM));
    }
    let mut buffer = [0u8; ROOM];
    let mut filler = Filler { free: &mut buffer, closed: false };
    let _ = fmt::write(&mut filler, words);
    let filled = ROOM - filler.free.len();
    send(core::str::from_utf8(&buffer[..filled]).unwrap_or_default())
}

fn fitting_head(piece: &str, room: usize) -> &str {
    if piece.len() <= room {
        return piece;
    }
    let mut end = room;
    while !piece.is_char_boundary(end) {
        end -= 1;
    }
    &piece[..end]
}

struct Filler<'a> {
    free: &'a mut [u8],
    closed: bool,
}

impl fmt::Write for Filler<'_> {
    fn write_str(&mut self, piece: &str) -> fmt::Result {
        if self.closed {
            return Err(fmt::Error);
        }
        let head = fitting_head(piece, self.free.len());
        let (used, rest) = core::mem::take(&mut self.free).split_at_mut(head.len());
        used.copy_from_slice(head.as_bytes());
        self.free = rest;
        self.closed = head.len() < piece.len();
        if self.closed { Err(fmt::Error) } else { Ok(()) }
    }
}
