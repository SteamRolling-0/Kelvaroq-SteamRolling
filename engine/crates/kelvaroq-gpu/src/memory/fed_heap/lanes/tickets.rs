// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Batch, QUEUE, merge_sorted, merge_sources};
use std::sync::OnceLock;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_FEED_TICKET_INDEX").is_some_and(|v| v == "1"))
}

const LIMIT: u64 = 65_536;
type Step = (u64, u32, u32);

pub(super) fn merge(
    steps: &mut Vec<Step>,
    offsets: &mut Vec<u32>,
    taken: &[Batch],
    queue: impl Iterator<Item = u64> + Clone,
) {
    let runs = super::runs::enabled()
        && super::super::coalesce::split() != super::super::coalesce::Split::Off;
    merge_with_fallback(steps, offsets, taken, queue, runs);
}

fn merge_with_fallback(
    steps: &mut Vec<Step>,
    offsets: &mut Vec<u32>,
    taken: &[Batch],
    queue: impl Iterator<Item = u64> + Clone,
    runs: bool,
) {
    let source = || {
        taken
            .iter()
            .enumerate()
            .flat_map(|(lane, batch)| {
                batch
                    .entries
                    .iter()
                    .enumerate()
                    .map(move |(i, e)| (e.ticket, lane as u32, i as u32))
            })
            .chain(queue.clone().enumerate().map(|(i, t)| (t, QUEUE, i as u32)))
    };
    let (mut first, mut last, mut n) = (u64::MAX, 0, 0usize);
    for (t, _, _) in source() {
        first = first.min(t);
        last = last.max(t);
        n += 1;
    }
    if n < 16 || n > u32::MAX as usize || last - first >= LIMIT.min(3 * n as u64) {
        if runs {
            return merge_sources(steps, taken, queue, true);
        }
        return merge_sorted(steps, taken, queue);
    }
    offsets.clear();
    offsets.resize((last - first) as usize + 1, 0);
    for (t, _, _) in source() {
        offsets[(t - first) as usize] += 1;
    }
    let mut start = 0;
    for count in offsets.iter_mut() {
        let len = *count;
        *count = start;
        start += len;
    }
    steps.resize(n, (0, 0, 0));
    for step in source() {
        let next = &mut offsets[(step.0 - first) as usize];
        steps[*next as usize] = step;
        *next += 1;
    }
}
