// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use super::super::{
    GATE_CEILING_HEAPS, GATE_CEILING_REFUSED, GRAIN_OWN, OWN_HEAP, PAST_CAP, PAST_TARGET, PLACED, totals,
};
use super::{PEAK_HELD, real_size_on};

const EVERY: u64 = 30;

#[derive(Default, Clone, Copy)]
struct Seen {
    placed: u64,
    past_target: u64,
    own: u64,
    bound_own: u64,
    granted: u64,
    refused: u64,
    held_off: u64,
    heaps: u64,
    heap_bytes: u64,
}

static LAST: Mutex<Seen> = Mutex::new(Seen {
    placed: 0,
    past_target: 0,
    own: 0,
    bound_own: 0,
    granted: 0,
    refused: 0,
    held_off: 0,
    heaps: 0,
    heap_bytes: 0,
});

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn say() {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_secs();
    let due = NEXT.load(Relaxed);
    if now < due || NEXT.compare_exchange(due, now + EVERY, Relaxed, Relaxed).is_err() {
        return;
    }
    let t = totals();
    let [heaps, _, heap_bytes] = crate::textures::heap::blocks().unwrap_or_default();
    let now_seen = Seen {
        placed: t[PLACED],
        past_target: t[PAST_TARGET],
        own: t[OWN_HEAP],
        bound_own: t[GRAIN_OWN],
        granted: t[GATE_CEILING_HEAPS],
        refused: t[GATE_CEILING_REFUSED],
        held_off: t[PAST_CAP],
        heaps,
        heap_bytes,
    };
    let peak = PEAK_HELD.swap(0, Relaxed);
    let before = std::mem::replace(&mut *LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner), now_seen);
    let d = |a: u64, b: u64| a.saturating_sub(b);
    let (placed, past_target, own) =
        (d(now_seen.placed, before.placed), d(now_seen.past_target, before.past_target), d(now_seen.own, before.own));
    let (granted, refused) = (d(now_seen.granted, before.granted), d(now_seen.refused, before.refused));
    let held_off = d(now_seen.held_off, before.held_off);
    if placed + own + granted + refused + held_off == 0 && peak == 0 {
        return;
    }
    tracing::info!(
        "streamed textures' heaps over {EVERY} s (KELVAROQ_GATE_REAL_SIZE {}): {placed} placed, {} in the heaps there \
         were, {past_target} in a heap made past the gate's refusal, {own} in a heap of their own ({} for the waste \
         bound); {held_off} refused by the gate, second chances {granted} granted and {refused} refused; the pools' heaps \
         {heaps} ({:+}), the allocator's {} MB ({:+} MB); the most room held at once {} MB",
        if real_size_on() { "on" } else { "off" },
        placed.saturating_sub(past_target + own),
        d(now_seen.bound_own, before.bound_own),
        i128::from(heaps) - i128::from(before.heaps),
        heap_bytes >> 20,
        (i128::from(heap_bytes) - i128::from(before.heap_bytes)) >> 20,
        peak >> 20
    );
}
