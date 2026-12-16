// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Reg;

pub(super) const SLOTS: usize = 513;

const SCC_SLOT: usize = 256;

const WORDS: usize = SLOTS.div_ceil(64);

pub(super) fn slot(reg: Reg) -> usize {
    match reg {
        Reg::S(code) => usize::from(code),
        Reg::Scc => SCC_SLOT,
        Reg::V(n) => SCC_SLOT + 1 + usize::from(n),
    }
}

pub(super) fn reg_at(slot: usize) -> Reg {
    match slot {
        0..SCC_SLOT => Reg::S(slot as u8),
        SCC_SLOT => Reg::Scc,
        _ => Reg::V((slot - SCC_SLOT - 1) as u8),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct RegisterSet([u64; WORDS]);

impl RegisterSet {
    pub(super) fn insert(&mut self, slot: usize) -> bool {
        let (word, bit) = (slot / 64, 1u64 << (slot % 64));
        let fresh = self.0[word] & bit == 0;
        self.0[word] |= bit;
        fresh
    }

    pub(super) fn contains(&self, slot: usize) -> bool {
        self.0[slot / 64] >> (slot % 64) & 1 != 0
    }

    pub(super) fn add_all(&mut self, other: &RegisterSet) {
        for (word, more) in self.0.iter_mut().zip(other.0) {
            *word |= more;
        }
    }

    pub(super) fn without(&self, other: &RegisterSet) -> RegisterSet {
        let mut kept = *self;
        for (word, gone) in kept.0.iter_mut().zip(other.0) {
            *word &= !gone;
        }
        kept
    }

    pub(super) fn slots(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(at, word)| {
            let mut rest = word;
            std::iter::from_fn(move || {
                (rest != 0).then(|| {
                    let low = rest.trailing_zeros() as usize;
                    rest &= rest - 1;
                    64 * at + low
                })
            })
        })
    }
}
