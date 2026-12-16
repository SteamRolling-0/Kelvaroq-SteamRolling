// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(in crate::pipeline) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var("KELVAROQ_PIPELINE_RECURRENT").ok().as_deref());
        if on {
            tracing::info!("pipelines: recurrent manifest draws first under the retention limit");
        }
        on
    })
}

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(in crate::pipeline) fn recurrent(seen: u32) -> bool {
    seen >= 4
}

pub(super) fn limit(most: usize) -> Option<u64> {
    (enabled() && most != usize::MAX).then_some(most as u64)
}

pub(super) fn visit(
    order: &[String],
    local: usize,
    repeated: Option<&HashSet<String>>,
    mut take: impl FnMut(&str),
) {
    let Some(repeated) = repeated else {
        for key in order {
            take(key);
        }
        return;
    };
    let (own, shipped) = order.split_at(local);
    for key in own {
        take(key);
    }
    for frequent in [true, false] {
        for key in shipped {
            if repeated.contains(key) == frequent {
                take(key);
            }
        }
    }
}

pub(super) fn claim(queued: &AtomicU64, asked: &AtomicU64, cap: Option<u64>) -> bool {
    if let Some(max) = cap
        && (asked.load(Relaxed) != u64::MAX
            || queued
                .fetch_update(Relaxed, Relaxed, |n| (n < max).then(|| n + 1))
                .is_err())
    {
        return false;
    }
    if asked
        .compare_exchange(u64::MAX, 0, Relaxed, Relaxed)
        .is_err()
    {
        if cap.is_some() {
            queued.fetch_sub(1, Relaxed);
        }
        return false;
    }
    if cap.is_none() {
        queued.fetch_add(1, Relaxed);
    }
    true
}
