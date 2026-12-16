// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var("KELVAROQ_MIP_KEEP_RETURNS").ok().as_deref());
        tracing::info!(
            on,
            "kept mip textures: one the title asked for again while it was kept gets a second \
             chance before it is dropped for room (KELVAROQ_MIP_KEEP_RETURNS, =0 off)"
        );
        on
    })
}

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) fn spare_oldest<K>(
    kept: &mut BTreeMap<u64, K>,
    tick: &mut u64,
    mut take: impl FnMut(&K, u64) -> bool,
) -> usize {
    let most = kept.len();
    let mut moved = 0;
    while moved < most {
        let Some((&since, entry)) = kept.first_key_value() else {
            break;
        };
        let next = *tick + 1;
        if !take(entry, next) {
            break;
        }
        let Some(entry) = kept.remove(&since) else {
            break;
        };
        *tick = next;
        kept.insert(next, entry);
        moved += 1;
    }
    if moved > 0 {
        COUNTS[SPARED].fetch_add(moved as u64, Relaxed);
    }
    moved
}

const FOUND: usize = 0;
const NOT_FOUND: usize = 1;
const SPARED: usize = 2;
const RETURNED_DROPPED: usize = 3;
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(super) fn found() {
    COUNTS[FOUND].fetch_add(1, Relaxed);
}

pub(super) fn not_found() {
    COUNTS[NOT_FOUND].fetch_add(1, Relaxed);
}

pub(super) fn returned_dropped() {
    COUNTS[RETURNED_DROPPED].fetch_add(1, Relaxed);
}

pub(super) fn report() {
    static SAID: Mutex<Option<(Instant, [u64; 4])>> = Mutex::new(None);
    let now: [u64; 4] = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
    if now == [0; 4] {
        return;
    }
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said
            .as_ref()
            .is_some_and(|(at, last)| *last == now || at.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        *said = Some((Instant::now(), now));
    }
    let [found, not_found, spared, dropped] = now;
    tracing::info!(
        "kept mip textures since the start: {found} changes answered from a kept texture \
         (returns), {not_found} read (not kept), {spared} second chances given, {dropped} \
         textures asked for again dropped all the same (KELVAROQ_MIP_KEEP_RETURNS {})",
        if enabled() { "on" } else { "off" }
    );
}
