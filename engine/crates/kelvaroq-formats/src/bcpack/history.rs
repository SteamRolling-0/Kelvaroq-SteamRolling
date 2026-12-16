// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const RING: usize = 256;

pub(super) fn references(record: &[u8], paired: bool) -> (u8, u8) {
    let (step, indices) =
        if paired { (weave(record[0], record[1]), weave(record[2], record[3])) } else { (record[0], record[1]) };
    let back = (step >> 1) ^ if step & 1 != 0 { 0xFF } else { 0 };
    (indices.wrapping_add(back), indices)
}

fn weave(even: u8, odd: u8) -> u8 {
    (0..4).fold(0, |byte, k| byte | (((even >> k) & 1) << (2 * k)) | (((odd >> k) & 1) << (2 * k + 1)))
}

pub(super) struct History<'a, T> {
    ring: Vec<T>,
    dictionary: &'a [T],
    null: T,
}

impl<'a, T: Copy> History<'a, T> {
    pub(super) fn new(null: T, dictionary: &'a [T]) -> History<'a, T> {
        History { ring: vec![null; RING], dictionary, null }
    }

    pub(super) fn sized(null: T, dictionary: &'a [T], blocks: usize) -> History<'a, T> {
        History { ring: vec![null; blocks.clamp(1, RING)], dictionary, null }
    }

    #[inline]
    pub(super) fn named(&self, block: usize, r: u8) -> &T {
        let r = usize::from(r);
        match r {
            0 => &self.null,
            _ if r <= block => &self.ring[(block - r) % RING],
            _ => &self.dictionary[r - block - 1],
        }
    }

    #[inline]
    pub(super) fn keep(&mut self, block: usize, rebuilt: T) {
        self.ring[block % RING] = rebuilt;
    }
}
