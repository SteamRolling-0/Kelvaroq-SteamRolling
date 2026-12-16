// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Volume, enabled, regions, shadow::Shadow};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{LazyLock, Mutex, MutexGuard};

const PAGE: usize = 64 << 10;
type Key = [usize; 2];

#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Totals {
    pub live: Volume,
    pub peak: Volume,
    pub unknown: u64,
}

struct CopyRange {
    start: usize,
    end: usize,
    bytes: u64,
    shared: usize,
}

#[derive(Default)]
struct Page {
    key: Option<Key>,
    copies: Vec<u64>,
}

#[derive(Default)]
struct Index {
    copies: HashMap<u64, CopyRange>,
    pages: BTreeMap<usize, Page>,
    owners: HashMap<Key, HashMap<u64, usize>>,
    pending: BTreeSet<usize>,
    totals: Totals,
}

impl Index {
    fn shared(&mut self, id: u64, add: bool) {
        let Some(copy) = self.copies.get_mut(&id) else {
            return;
        };
        let live = &mut self.totals.live;
        if add {
            copy.shared += 1;
            if copy.shared == 1 {
                live.calls += 1;
                live.bytes += copy.bytes;
            }
        } else {
            copy.shared -= 1;
            if copy.shared == 0 {
                live.calls -= 1;
                live.bytes -= copy.bytes;
            }
        }
    }

    fn attach(&mut self, key: Key, id: u64) {
        let owners = self.owners.entry(key).or_default();
        let refs = owners.entry(id).or_default();
        *refs += 1;
        if *refs > 1 || owners.len() == 1 {
            return;
        }
        if owners.len() == 2
            && let Some(other) = owners.keys().copied().find(|&n| n != id)
        {
            self.shared(other, true);
        }
        self.shared(id, true);
    }

    fn detach(&mut self, key: Key, id: u64) {
        let Some(owners) = self.owners.get_mut(&key) else {
            return;
        };
        let Some(refs) = owners.get_mut(&id) else {
            return;
        };
        *refs -= 1;
        if *refs != 0 {
            return;
        }
        owners.remove(&id);
        if owners.is_empty() {
            self.owners.remove(&key);
            return;
        }
        if owners.len() == 1
            && let Some(other) = owners.keys().next().copied()
        {
            self.shared(other, false);
        }
        self.shared(id, false);
    }

    fn add(&mut self, id: u64, address: usize, bytes: usize) {
        if bytes == 0 || self.copies.contains_key(&id) {
            return;
        }
        let start = address & !(PAGE - 1);
        let end = address.saturating_add(bytes);
        self.copies.insert(
            id,
            CopyRange {
                start,
                end,
                bytes: bytes as u64,
                shared: 0,
            },
        );
        for at in (start..end).step_by(PAGE) {
            let page = self.pages.entry(at).or_default();
            if page.copies.is_empty() {
                self.pending.insert(at);
            }
            page.copies.push(id);
            if let Some(key) = page.key {
                self.attach(key, id);
            }
        }
    }

    fn drop_copy(&mut self, id: u64) {
        let Some(range) = self.copies.get(&id) else {
            return;
        };
        for at in (range.start..range.end).step_by(PAGE) {
            let Some(page) = self.pages.get_mut(&at) else {
                continue;
            };
            let key = page.key;
            page.copies.retain(|&n| n != id);
            if page.copies.is_empty() {
                self.pages.remove(&at);
                self.pending.remove(&at);
            }
            if let Some(key) = key {
                self.detach(key, id);
            }
        }
        self.copies.remove(&id);
    }

    fn invalidate(&mut self, address: usize, bytes: usize) {
        let start = address & !(PAGE - 1);
        let end = address.saturating_add(bytes);
        let mut stale = Vec::new();
        for (&at, page) in self.pages.range_mut(start..end) {
            self.pending.insert(at);
            if let Some(key) = page.key.take() {
                stale.extend(page.copies.iter().map(|&id| (key, id)));
            }
        }
        for (key, id) in stale {
            self.detach(key, id);
        }
    }

    fn resolve(&mut self, pages: impl Fn(usize, usize) -> Option<Vec<(usize, Key)>>) {
        while let Some(&start) = self.pending.first() {
            let mut end = start;
            for &at in &self.pending {
                if at != end {
                    break;
                }
                end = end.saturating_add(PAGE);
            }
            let Some(mapped) = pages(start, end) else {
                self.totals.unknown += 1;
                break;
            };
            for at in (start..end).step_by(PAGE) {
                self.pending.remove(&at);
            }
            for (at, key) in mapped {
                if let Some(page) = self.pages.get_mut(&at) {
                    page.key = Some(key);
                    for id in page.copies.clone() {
                        self.attach(key, id);
                    }
                }
            }
        }
        if self.totals.live.bytes > self.totals.peak.bytes {
            self.totals.peak = self.totals.live;
        }
    }
}

fn index() -> MutexGuard<'static, Index> {
    static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(Default::default);
    INDEX.lock().unwrap_or_else(|e| e.into_inner())
}

#[inline]
pub(crate) fn created(copy: &Shadow) {
    if enabled() {
        let (start, bytes) = copy.span();
        let mut state = index();
        state.add(copy.id(), start as usize, bytes as usize);
        state.resolve(regions::pool_pages);
    }
}

#[inline]
pub(crate) fn dropped(copy: &Shadow) {
    if enabled() {
        index().drop_copy(copy.id());
    }
}

#[inline]
pub(crate) fn remapped(at: usize, len: usize) {
    if enabled() {
        index().invalidate(at, len);
    }
}

pub(super) fn drain() -> Totals {
    let mut state = index();
    state.resolve(regions::pool_pages);
    let result = state.totals;
    state.totals.peak = result.live;
    state.totals.unknown = 0;
    result
}
