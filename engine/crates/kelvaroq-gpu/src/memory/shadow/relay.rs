// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use super::{merge_piece, outside, store_runs};

pub(super) fn keep_unstored() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_RELAY_KEEP_UNSTORED")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    })
}

pub(super) fn land_stretch(
    title_at: usize,
    card: &[u8],
    held: &mut [u8],
    title: &mut [u8],
    parts: &[(usize, usize)],
    keep_missed: bool,
) -> usize {
    let mut runs = Vec::new();
    for &(a, b) in parts {
        merge_piece(&card[a..b], &held[a..b], &mut title[a..b], a, &mut runs);
    }
    let mut missed = Vec::new();
    let stored = store_runs(title_at, title, &runs, keep_missed.then_some(&mut missed));
    for &(a, b) in parts {
        adopt_stored(&mut held[a..b], &card[a..b], a, &missed);
    }
    stored
}

pub(super) fn adopt_stored(held: &mut [u8], card: &[u8], from: usize, missed: &[(usize, usize)]) {
    if missed.is_empty() {
        held.copy_from_slice(card);
        return;
    }
    let refused = missed.iter().map(|&(a, n)| (a, a + n)).collect();
    for (a, b) in outside(from, from + held.len(), refused) {
        held[a - from..b - from].copy_from_slice(&card[a - from..b - from]);
    }
}
