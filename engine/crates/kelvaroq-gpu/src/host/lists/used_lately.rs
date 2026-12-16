// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

const SLOTS: usize = 16;

#[derive(Default)]
pub(crate) struct UsedLately {
    copies: [AtomicUsize; SLOTS],
    wanted: [AtomicU32; SLOTS],
}

impl UsedLately {
    fn slot(copy: usize) -> usize {
        copy.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - SLOTS.trailing_zeros())
    }

    #[inline]
    pub(super) fn holds(&self, copy: usize, wanted: u32) -> bool {
        on() && self.holds_now(copy, wanted)
    }

    fn holds_now(&self, copy: usize, wanted: u32) -> bool {
        let s = Self::slot(copy);
        self.copies[s].load(Relaxed) == copy && self.wanted[s].load(Relaxed) == wanted
    }

    pub(super) fn note(&self, copy: usize, wanted: u32, cacheable: bool) {
        let s = Self::slot(copy);
        if cacheable {
            self.wanted[s].store(wanted, Relaxed);
            self.copies[s].store(copy, Relaxed);
        } else if self.copies[s].load(Relaxed) == copy {
            self.copies[s].store(0, Relaxed);
        }
    }

    pub(super) fn forget(&self) {
        self.copies.iter().for_each(|c| c.store(0, Relaxed));
    }
}

pub(super) fn note_use(
    last: &mut u32,
    seen: &mut u32,
    written: &mut bool,
    wanted: u32,
    write: bool,
    class: u32,
) -> (u32, bool) {
    let before = std::mem::replace(last, class);
    if before != class {
        *seen = 0;
    }
    let new = *seen & wanted != wanted || wanted == 0 && before != class;
    *seen |= wanted;
    *written |= write;
    (before, new)
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_USES_LATELY").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "recording: a texture used again as before {} (KELVAROQ_USES_LATELY)",
            if on { "takes no lock" } else { "takes the list's lock" }
        );
        on
    })
}
