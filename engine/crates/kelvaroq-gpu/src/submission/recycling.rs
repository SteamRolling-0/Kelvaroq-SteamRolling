// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LIST_RESERVE").is_some_and(|v| v == "1"))
}

const WORDS: usize = 16;

pub(super) struct Ran<'a> {
    order: &'a [usize],
    mask: Option<[u64; WORDS]>,
}

impl<'a> Ran<'a> {
    pub(super) fn new(order: &'a [usize], lists: usize, index: bool) -> Self {
        let mask = (index && lists <= WORDS * 64 && order.len() >= 8).then(|| {
            let mut bits = [0; WORDS];
            for &i in order {
                if i < lists {
                    bits[i / 64] |= 1u64 << (i % 64);
                }
            }
            bits
        });
        Self { order, mask }
    }

    pub(super) fn contains(&self, i: usize) -> bool {
        match &self.mask {
            Some(bits) => bits[i / 64] & (1u64 << (i % 64)) != 0,
            None => self.order.contains(&i),
        }
    }
}
