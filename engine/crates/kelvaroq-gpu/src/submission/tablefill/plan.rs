// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::OnceLock;

use super::CLASS_SHIFT;

pub(in crate::submission) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_TABLE_PLANS").is_some_and(|v| v == "1"))
}

const LIMIT: usize = 64;
const SLOTS: usize = 16;
type Runs = [(u32, u32); 3];

struct Plan {
    count: u32,
    runs: Runs,
    words: [u8; LIMIT * 4],
    slots: [u32; LIMIT],
}

impl Plan {
    const EMPTY: Self = Self {
        count: 0,
        runs: [(0, 0); 3],
        words: [0; LIMIT * 4],
        slots: [0; LIMIT],
    };

    fn append(&mut self, count: u32, runs: Runs, raw: &[u8], out: &mut Vec<u32>) -> bool {
        let n = raw.len() / 4;
        if self.count != count || self.runs != runs || &self.words[..raw.len()] != raw {
            self.runs = Self::EMPTY.runs;
            let mut words = raw.chunks_exact(4);
            let mut slots = self.slots.iter_mut();
            for (class, len) in runs {
                for (slot, word) in slots.by_ref().zip(words.by_ref()).take(len as usize) {
                    let k = u32::from(u16::from_le_bytes([word[2], word[3]])) & 0x3ff;
                    if k >= count {
                        return false;
                    }
                    *slot = k | class << CLASS_SHIFT;
                }
            }
            self.words[..raw.len()].copy_from_slice(raw);
            self.count = count;
            self.runs = runs;
        }
        out.extend_from_slice(&self.slots[..n]);
        true
    }
}

thread_local! {
    static PLANS: RefCell<[Plan; SLOTS]> = const { RefCell::new([const { Plan::EMPTY }; SLOTS]) };
}

pub(super) fn append(layout: u64, count: u32, runs: Runs, out: &mut Vec<u32>) -> bool {
    let n: usize = runs.iter().map(|r| r.1 as usize).sum();
    if n == 0 || n > LIMIT {
        return false;
    }
    let raw = unsafe { std::slice::from_raw_parts((layout + 24) as *const u8, n * 4) };
    let slot = ((layout >> 3) ^ (layout >> 9)) as usize % SLOTS;
    PLANS.with_borrow_mut(|plans| plans[slot].append(count, runs, raw, out))
}
