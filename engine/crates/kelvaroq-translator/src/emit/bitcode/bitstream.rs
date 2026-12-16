// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const END_BLOCK: u64 = 0;
const ENTER_SUBBLOCK: u64 = 1;
const UNABBREV_RECORD: u64 = 3;
const TOP_WIDTH: u32 = 2;

pub(super) struct Bitstream {
    bytes: Vec<u8>,
    pending: u64,
    filled: u32,
    width: u32,
    open: Vec<(usize, u32)>,
}

impl Bitstream {
    pub(super) fn new(magic: [u8; 4]) -> Self {
        Bitstream {
            bytes: magic.to_vec(),
            pending: 0,
            filled: 0,
            width: TOP_WIDTH,
            open: Vec::new(),
        }
    }

    fn fixed(&mut self, value: u64, count: u32) {
        debug_assert!(count <= 32 && value >> count == 0);
        self.pending |= value << self.filled;
        self.filled += count;
        if self.filled >= 32 {
            self.bytes.extend_from_slice(&(self.pending as u32).to_le_bytes());
            self.pending >>= 32;
            self.filled -= 32;
        }
    }

    fn vbr(&mut self, value: u64, width: u32) {
        let payload = width - 1;
        let mut rest = value;
        loop {
            let chunk = rest & ((1 << payload) - 1);
            rest >>= payload;
            let follows = u64::from(rest != 0);
            self.fixed(chunk | (follows << payload), width);
            if rest == 0 {
                break;
            }
        }
    }

    fn align(&mut self) {
        if self.filled > 0 {
            self.fixed(0, 32 - self.filled);
        }
    }

    pub(super) fn enter(&mut self, id: u32, width: u32) {
        self.fixed(ENTER_SUBBLOCK, self.width);
        self.vbr(u64::from(id), 8);
        self.vbr(u64::from(width), 4);
        self.align();
        self.open.push((self.bytes.len(), self.width));
        self.bytes.extend_from_slice(&[0; 4]);
        self.width = width;
    }

    pub(super) fn exit(&mut self) {
        self.fixed(END_BLOCK, self.width);
        self.align();
        let (at, outer) = self.open.pop().expect("a block to close");
        let words = (self.bytes.len() - at - 4) / 4;
        let words = u32::try_from(words).expect("a block under 2^32 words");
        self.bytes[at..at + 4].copy_from_slice(&words.to_le_bytes());
        self.width = outer;
    }

    pub(super) fn record(&mut self, code: u32, ops: &[u64]) {
        self.fixed(UNABBREV_RECORD, self.width);
        self.vbr(u64::from(code), 6);
        self.vbr(ops.len() as u64, 6);
        for &op in ops {
            self.vbr(op, 6);
        }
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        debug_assert!(self.open.is_empty(), "every block closed");
        self.align();
        self.bytes
    }
}
