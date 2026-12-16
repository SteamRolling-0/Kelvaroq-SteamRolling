// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(super) struct FrameReader<'a> {
    data: &'a [u8],
    position: usize,
    limit: usize,
}

impl<'a> FrameReader<'a> {
    pub(super) fn new(data: &'a [u8], bits: usize) -> Self {
        FrameReader {
            data,
            position: 0,
            limit: bits.min(data.len().saturating_mul(8)),
        }
    }

    pub(super) fn position(&self) -> usize {
        self.position
    }

    pub(super) fn limit(&self) -> usize {
        self.limit
    }

    pub(super) fn overread(&self) -> bool {
        self.position > self.limit
    }

    #[inline]
    pub(super) fn peek(&self) -> u32 {
        let byte = self.position >> 3;
        let word = match self.data.get(byte..byte + 8) {
            Some(bytes) => u64::from_be_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            None => self.padded_word(byte),
        };
        ((word << (self.position & 7)) >> 32) as u32
    }

    #[cold]
    fn padded_word(&self, byte: usize) -> u64 {
        let mut word = [0u8; 8];
        if let Some(rest) = self.data.get(byte..) {
            let count = rest.len().min(word.len());
            word[..count].copy_from_slice(&rest[..count]);
        }
        u64::from_be_bytes(word)
    }

    #[inline]
    pub(super) fn skip(&mut self, count: usize) {
        self.position = self.position.saturating_add(count);
    }

    #[inline]
    pub(super) fn read(&mut self, count: u32) -> u32 {
        let value = (u64::from(self.peek()) << count) >> 32;
        self.skip(count as usize);
        value as u32
    }

    pub(super) fn read_signed(&mut self, count: u32) -> i32 {
        let sign = 1i32 << (count - 1);
        (self.read(count) as i32 ^ sign) - sign
    }

    #[inline]
    pub(super) fn bit(&mut self) -> bool {
        let at = self.position;
        self.skip(1);
        self.data
            .get(at >> 3)
            .is_some_and(|&byte| byte & (0x80 >> (at & 7)) != 0)
    }

    pub(super) fn large_value(&mut self) -> u32 {
        let mut width = 8;
        for extra in [8, 8, 7] {
            if !self.bit() {
                break;
            }
            width += extra;
        }
        self.read(width)
    }
}
