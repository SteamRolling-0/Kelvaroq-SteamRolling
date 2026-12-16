// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::OnceLock;

type Step = (u64, u32, u32);

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_FEED_TICKET_RUNS").is_some_and(|v| v == "1"))
}

pub(super) fn drain(
    steps: &mut Vec<Step>,
    heads: &mut BinaryHeap<Reverse<Step>>,
    ticket_of: impl Fn(u32, u32) -> Option<u64>,
) {
    while let Some(Reverse(first)) = heads.pop() {
        let (_, source, mut index) = first;
        let limit = heads.peek().map(|head| head.0);
        steps.push(first);
        index += 1;
        while let Some(ticket) = ticket_of(source, index) {
            let next = (ticket, source, index);
            if limit.is_some_and(|head| next > head) {
                heads.push(Reverse(next));
                break;
            }
            steps.push(next);
            index += 1;
        }
    }
}
