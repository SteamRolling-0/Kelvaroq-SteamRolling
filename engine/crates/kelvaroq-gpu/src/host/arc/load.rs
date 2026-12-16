// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::submission::queue::host_queues::GRAPHICS;

const BUSY_MS: f32 = 64.0;
const BUSY_LISTS: usize = 12;
const MAX_INTERVALS: usize = 8;
const NOTICE_MS: u64 = 3_000;
static NOTICE_UNTIL: AtomicU64 = AtomicU64::new(0);

fn requested(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

fn stride(
    arc: bool,
    enabled: bool,
    queue: usize,
    sample: impl FnOnce() -> (usize, Option<f32>),
) -> Option<usize> {
    if !arc || !enabled || queue != GRAPHICS {
        return None;
    }
    let (lists, busy) = sample();
    let (minimum, target): (usize, usize) =
        if busy.is_some_and(|ms| ms.is_finite() && ms >= BUSY_MS) {
            (BUSY_LISTS, 4)
        } else {
            (32, 8)
        };
    (lists >= minimum).then(|| target.max(lists.div_ceil(MAX_INTERVALS)))
}

pub(in crate::host) fn target(queue: usize, counts: impl Iterator<Item = usize>) -> Option<usize> {
    static ENABLED: LazyLock<bool> =
        LazyLock::new(|| requested(std::env::var_os("KELVAROQ_ARC_LOAD_GUARD").as_deref()));
    stride(super::on_discrete_arc(), *ENABLED, queue, || {
        (counts.sum(), crate::overlay::perf::card_time()[0])
    })
}

pub(in crate::host) fn limited(guest_lists: usize, groups: usize) {
    let now = crate::host::now_ms();
    if NOTICE_UNTIL.fetch_max(now.saturating_add(NOTICE_MS), Relaxed) == 0 {
        tracing::info!(target: "kelvaroq_gpu::host", guest_lists, groups, "Arc graphics load limited");
    }
}

pub(crate) fn visible() -> bool {
    let until = NOTICE_UNTIL.load(Relaxed);
    until != 0 && crate::host::now_ms() < until
}
