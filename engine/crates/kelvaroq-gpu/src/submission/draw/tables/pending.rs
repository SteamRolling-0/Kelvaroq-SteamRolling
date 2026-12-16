// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use super::OWED;
use crate::submission::tablefill::INDEX;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_TABLE_INLINE_OWED").is_some_and(|v| v == "1"))
}

fn use_direct(setting: Option<&std::ffi::OsStr>, plans: bool, inline: bool) -> bool {
    !plans && !inline && setting.is_none_or(|v| v != "0")
}

pub(super) fn direct() -> bool {
    static DIRECT: OnceLock<bool> = OnceLock::new();
    *DIRECT.get_or_init(|| {
        use_direct(
            std::env::var_os("KELVAROQ_TABLE_DIRECT").as_deref(),
            crate::submission::tablefill::plan::enabled(),
            enabled(),
        )
    })
}

pub(super) struct Pending<'a, const DIRECT: bool> {
    bits: &'a mut [u64],
    count: u32,
    inline: bool,
}

impl<'a, const DIRECT: bool> Pending<'a, DIRECT> {
    pub(super) fn begin(bits: &'a mut Vec<u64>, shaped: &mut u64, slots: usize) -> Self {
        Self::new(bits, shaped, slots, !DIRECT && enabled())
    }

    fn new(bits: &'a mut Vec<u64>, shaped: &mut u64, slots: usize, inline: bool) -> Self {
        *shaped = shaped.wrapping_add(1);
        bits.clear();
        bits.resize(slots.div_ceil(64), 0);
        Self {
            bits,
            count: 0,
            inline,
        }
    }

    #[inline]
    fn mark(&mut self, entry: u32) {
        if entry & OWED != 0 {
            let k = (entry & INDEX) as usize;
            self.bits[k / 64] |= 1 << (k % 64);
            self.count += 1;
        }
    }

    #[inline]
    pub(super) fn entry(&mut self, entry: u32) {
        if !DIRECT && self.inline {
            self.mark(entry);
        }
    }

    pub(super) fn finish(mut self, entries: &[u32]) -> u32 {
        if DIRECT || !self.inline {
            for &entry in entries {
                self.mark(entry);
            }
        }
        self.count
    }
}
