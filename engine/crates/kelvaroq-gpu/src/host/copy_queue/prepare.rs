// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::time::Instant;

use super::{CopyClass, CopyLent, ID3D12Resource, Interface, Plan, ScatterQueue};
use crate::host::ahead;

thread_local! {
    static WORK: RefCell<Plan> = RefCell::new(Plan::default());
}

pub(super) fn eligible(copies: &[CopyLent<'_>]) -> bool {
    copies.len() <= 4096
        && copies
            .iter()
            .any(|c| c.len > 0 && c.at.checked_add(c.len).is_some())
}

struct Range {
    class: CopyClass,
    to: usize,
    from: usize,
    at: u64,
    offset: u64,
    len: u64,
}

fn retain(buffers: &mut Vec<ID3D12Resource>, resource: &ID3D12Resource) -> usize {
    if buffers
        .last()
        .is_none_or(|b| b.as_raw() != resource.as_raw())
    {
        buffers.push(resource.clone());
    }
    buffers.len() - 1
}

pub(super) fn enqueue(
    credit: ahead::Credit,
    number: u64,
    copies: &[CopyLent<'_>],
    scatter: Option<&'static ScatterQueue>,
) {
    let (mut targets, mut sources) = (Vec::new(), Vec::new());
    let ranges: Vec<_> = copies
        .iter()
        .map(|c| Range {
            class: c.class,
            to: retain(&mut targets, c.to),
            from: retain(&mut sources, c.from),
            at: c.at,
            offset: c.offset,
            len: c.len,
        })
        .collect();
    credit.submit(move |host| {
        let began = Instant::now();
        let lent: Vec<_> = ranges
            .iter()
            .map(|c| CopyLent {
                class: c.class,
                to: &targets[c.to],
                from: &sources[c.from],
                at: c.at,
                offset: c.offset,
                len: c.len,
            })
            .collect();
        WORK.with_borrow_mut(|plan| {
            assert!(host.plan_copies(number, &lent, scatter, plan, began));
        });
    });
}
