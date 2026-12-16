// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ops::Range;

pub(crate) const BATCH: usize = 64;

pub(crate) fn batch_ranges(len: usize, batch: usize) -> impl Iterator<Item = Range<usize>> {
    let batch = batch.max(1);
    (0..len)
        .step_by(batch)
        .map(move |start| start..(start + batch).min(len))
}

pub(crate) fn end_in_batches<T>(
    prepared: &[T],
    batch: usize,
    mut end: impl FnMut(&T),
    mut batch_done: impl FnMut(usize),
) {
    for range in batch_ranges(prepared.len(), batch) {
        let count = range.len();
        prepared[range].iter().for_each(&mut end);
        batch_done(count);
    }
}
