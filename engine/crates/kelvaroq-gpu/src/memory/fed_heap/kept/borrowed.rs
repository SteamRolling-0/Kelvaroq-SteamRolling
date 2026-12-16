// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::lanes::{Batch, LANE_MOST};
use super::{KEPT_CAP, Kept, Write};

const CAPTURED: u32 = 1 << 31;
const STRIDE: u32 = LANE_MOST as u32;
const _: () = assert!(KEPT_CAP < CAPTURED as usize && STRIDE.is_power_of_two());

fn location(source: u32, from: u32, len: u32) -> Option<u32> {
    if source >= CAPTURED / STRIDE || from.saturating_add(len) > STRIDE {
        return None;
    }
    Some(CAPTURED | (source * STRIDE + from))
}

fn slice(lanes: &[Batch], w: Write) -> &[u8] {
    let source = (w.from & !CAPTURED) / STRIDE;
    let offset = (w.from % STRIDE) as usize;
    &lanes[source as usize].bytes[offset..offset + w.len as usize]
}

impl Kept {
    pub(in super::super) fn borrowed_bytes(&self) -> usize {
        self.borrowed
    }

    pub(in super::super) fn keep_lane(
        &mut self,
        lanes: &[Batch],
        source: u32,
        at: u64,
        from: u32,
        len: u32,
    ) {
        let end = at + u64::from(len);
        let last = self
            .writes
            .last_mut()
            .filter(|w| w.at <= at && at <= w.end());
        let key = location(source, from, len);
        if let Some(last) = last {
            if last.from & CAPTURED != 0 {
                if at == last.end()
                    && (last.from & !CAPTURED) / STRIDE == source
                    && last.from % STRIDE + last.len == from
                    && key.is_some()
                {
                    last.len += len;
                    self.borrowed += len as usize;
                    self.mark(at, end);
                    return;
                }
                let offset = self.bytes.len();
                self.bytes.extend_from_slice(slice(lanes, *last));
                self.borrowed -= last.len as usize;
                last.from = offset as u32;
            }
        } else if let Some(from) = key {
            self.mark(at, end);
            self.writes.push(Write { at, from, len });
            self.borrowed += len as usize;
            return;
        }
        let bytes = &lanes[source as usize].bytes;
        let from = from as usize;
        self.keep(at, len as usize)
            .copy_from_slice(&bytes[from..from + len as usize]);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sources<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) lanes: &'a [Batch],
}

impl Sources<'_> {
    pub(super) fn put(self, w: Write, start: u64, into: &mut [u8]) {
        if w.from & CAPTURED == 0 {
            super::put(w, self.bytes, start, into);
        } else {
            let at = (w.at - start) as usize;
            into[at..at + w.len as usize].copy_from_slice(slice(self.lanes, w));
        }
    }
}
