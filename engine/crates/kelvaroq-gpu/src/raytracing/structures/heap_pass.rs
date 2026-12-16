// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{MutexGuard, OnceLock};

use super::{
    HeapSlotTable, HostList, SlotTarget, attach_keep_alive, attach_span, lock_heap_slots,
    lock_records, note_trace, peek_rt_state,
};
use crate::submission::descriptor::{self, host::By};

pub(super) static SLOTS_EPOCH: AtomicU64 = AtomicU64::new(0);

pub(super) fn lock_heap_slots_mut() -> MutexGuard<'static, Option<HeapSlotTable>> {
    let table = lock_heap_slots();
    SLOTS_EPOCH.fetch_add(1, Ordering::Relaxed);
    table
}

pub(super) struct Few<T, const N: usize> {
    head: [Option<T>; N],
    len: usize,
    rest: Vec<T>,
}

impl<T, const N: usize> Few<T, N> {
    pub(super) fn new() -> Self {
        Self {
            head: std::array::from_fn(|_| None),
            len: 0,
            rest: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, value: T) {
        if let Some(free) = self.head.get_mut(self.len) {
            *free = Some(value);
            self.len += 1;
        } else {
            self.rest.push(value);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &T> {
        self.head[..self.len].iter().flatten().chain(&self.rest)
    }
}

pub(super) struct Seen {
    pub(super) handle: u64,
    pub(super) title: u64,
    pub(super) shows: Option<SlotTarget>,
}

pub(super) type Snapshot = Few<Seen, 16>;

pub(super) fn snapshot() -> (Snapshot, u64) {
    let table = lock_heap_slots();
    let epoch = SLOTS_EPOCH.load(Ordering::Relaxed);
    let mut seen = Snapshot::new();
    for (&handle, (title, shows)) in table.iter().flat_map(|t| &t.by_handle) {
        seen.push(Seen {
            handle,
            title: *title,
            shows: shows.clone(),
        });
    }
    (seen, epoch)
}

pub(super) fn retire_stale(
    table: &mut HeapSlotTable,
    stale: impl IntoIterator<Item = (u64, u64)>,
) -> Vec<SlotTarget> {
    let mut gone = Vec::new();
    for (handle, title) in stale {
        let Entry::Occupied(slot) = table.by_handle.entry(handle) else {
            continue;
        };
        if slot.get().0 != title {
            continue;
        }
        if let (_, Some(shown)) = slot.remove() {
            gone.push(shown);
        }
    }
    gone
}

pub(super) fn drop_stale(stale: impl IntoIterator<Item = (u64, u64)>) {
    let gone = lock_heap_slots_mut()
        .as_mut()
        .map(|table| retire_stale(table, stale))
        .unwrap_or_default();
    for shown in gone {
        crate::host::retire(shown);
    }
}

pub(super) fn keep_slots(list: &HostList) -> usize {
    let (mut seen, epoch) = snapshot();
    let mut stale: Few<(u64, u64), 4> = Few::new();
    let mut unmade: Few<u64, 4> = Few::new();
    for slot in seen.iter() {
        if descriptor::structure_view_at(slot.handle) != Some(slot.title) {
            stale.push((slot.handle, slot.title));
        } else if slot.shows.is_none() {
            unmade.push(slot.handle);
        }
    }
    if !stale.is_empty() {
        drop_stale(stale.iter().copied());
    }
    for &handle in unmade.iter() {
        descriptor::remake(handle, By::Write);
    }
    if SLOTS_EPOCH.load(Ordering::Relaxed) != epoch {
        seen = snapshot().0;
    }
    let mut titles: Few<u64, 8> = Few::new();
    let mut shown = 0;
    for slot in seen.iter() {
        if let Some(target) = &slot.shows {
            shown += 1;
            keep_target(list, target);
        }
        if !titles.iter().any(|&t| t == slot.title) {
            titles.push(slot.title);
        }
    }
    keep_titles(list, &titles);
    shown
}

fn keep_target(list: &HostList, target: &SlotTarget) {
    list.keep(&target.resource);
    attach_span(list, &target.span);
    if let Some(holds) = &target.holds {
        attach_keep_alive(list, holds);
    }
}

fn keep_titles(list: &HostList, titles: &Few<u64, 8>) {
    let guard = lock_records();
    let Some(records) = guard.as_ref() else {
        return;
    };
    let pool = peek_rt_state().map_or(0, |state| state.copies.gpu);
    for top in titles
        .iter()
        .filter_map(|title| records.get(title))
        .filter(|record| record.top)
    {
        note_trace(list, top, pool);
        list.keep(&top.resource);
        attach_span(list, &top.span);
        if let Some(holds) = &top.holds {
            attach_keep_alive(list, holds);
        }
    }
}

pub(super) fn one_pass() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = one_pass_of(std::env::var("KELVAROQ_RT_HEAP_SLOTS_ONEPASS").ok().as_deref());
        tracing::info!(
            on,
            "host ray tracing: a dispatch reads the view heap's structure slots {} (KELVAROQ_RT_HEAP_SLOTS_ONEPASS{})",
            if on { "in one pass, a stale slot let go only while it names the same title" } else { "in three passes" },
            if on { "=0: three passes" } else { "=0" }
        );
        on
    })
}

fn one_pass_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}
