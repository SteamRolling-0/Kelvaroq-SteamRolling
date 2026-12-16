// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Built, Counts, Ground, Reads};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Extension {
    source: Ground,
    counts: Counts,
    chunk: usize,
    offset: u64,
    len: usize,
    reach: usize,
    null: u32,
}

impl Extension {
    fn new(built: &Built, reach: usize, null: u32) -> Self {
        Self {
            source: Ground {
                part: built.part,
                list: built.list,
                live: built.live,
                heap: built.heap,
                writes: built.writes,
            },
            counts: built.counts,
            chunk: built.chunk,
            offset: built.offset,
            len: built.words.len(),
            reach,
            null,
        }
    }
}

#[derive(Default)]
pub(in crate::submission::draw) struct StageWords {
    pub(super) words: Vec<u32>,
    extension: Option<Box<Extension>>,
    used: bool,
}

impl StageWords {
    pub(in crate::submission::draw) fn clear(&mut self) {
        use crate::host::Reuse;
        self.extension = None;
        self.words.reuse();
        self.used = false;
    }

    pub(super) fn begin(&mut self) {
        self.used = false;
        if self.extension.is_none() {
            self.words.clear();
        }
    }

    pub(super) fn append(
        &mut self,
        built: &Built,
        reach: usize,
        null: u32,
        retain: bool,
    ) -> (usize, bool) {
        let start = if self.used { self.words.len() } else { 0 };
        let key = (retain && !self.used).then(|| Extension::new(built, reach, null));
        self.used = true;
        if key.is_some() && self.extension.as_deref() == key.as_ref() {
            return (0, true);
        }
        if let Some(key) = key {
            **self.extension.get_or_insert_with(|| Box::new(key)) = key;
        } else {
            self.extension = None;
        }
        self.words.truncate(start);
        self.words.extend_from_slice(&built.words);
        self.words
            .resize(start + built.words.len().max(reach), null);
        (start, false)
    }

    pub(super) fn finish(&mut self, lone: bool, null: u32) -> &[u32] {
        if lone {
            self.extension = None;
            self.words.clear();
            self.words.push(null);
            return &self.words;
        }
        if !self.used {
            return &[];
        }
        &self.words
    }
}

pub(super) fn plain(
    built: &Built,
    reach: usize,
    half_dwords: &[u32],
    every_slot: bool,
    slot_bits: &[u64],
    reads: Reads<'_>,
) -> bool {
    reach <= built.words.len()
        && half_dwords.is_empty()
        && (built.bytes.is_empty()
            || (!every_slot && slot_bits.iter().all(|&bits| bits == 0))
            || !built.bytes.iter().any(|&k| {
                (every_slot
                    || slot_bits
                        .get(k as usize / 64)
                        .is_some_and(|w| w & (1 << (k % 64)) != 0))
                    && reads.has(k)
            }))
}
