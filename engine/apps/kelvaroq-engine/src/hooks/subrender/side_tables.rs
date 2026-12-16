// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::RwLock;
use std::sync::atomic::AtomicU64;

use kelvaroq_hle::record_lean::{self, Count, Piece};

pub(super) type SlotCells = [AtomicU64; 6];

pub(super) type ViewKey = (usize, usize, usize);

pub(super) fn slot_cells(entry: usize) -> &'static SlotCells {
    if record_lean::on(Piece::Subrender) {
        slot_cells_lean(entry)
    } else {
        slot_cells_locked(entry)
    }
}

pub(super) fn made_slot_cells(entry: usize) -> Option<&'static SlotCells> {
    if record_lean::on(Piece::Subrender) {
        SLOT_SHARDS[shard(word_hash(entry))].get(entry)
    } else {
        let map = EXTRA_SLOT_CELLS.read().unwrap_or_else(|e| e.into_inner());
        map.as_ref().and_then(|map| map.get(&entry).copied())
    }
}

pub(super) fn depth_view(key: ViewKey) -> usize {
    if record_lean::on(Piece::Subrender) {
        depth_view_lean(key)
    } else {
        depth_view_locked(key)
    }
}

static EXTRA_SLOT_CELLS: RwLock<Option<HashMap<usize, &'static SlotCells>>> = RwLock::new(None);

#[repr(C, align(16))]
struct GuestView([u8; 32]);

static EXTRA_DEPTH_VIEWS: RwLock<Option<HashMap<ViewKey, usize>>> = RwLock::new(None);

fn new_cells() -> &'static SlotCells {
    Box::leak(Box::new([const { AtomicU64::new(0) }; 6]))
}

fn new_view() -> usize {
    Box::leak(Box::new(GuestView([0; 32]))) as *mut GuestView as usize
}

fn slot_cells_locked(entry: usize) -> &'static SlotCells {
    let known = EXTRA_SLOT_CELLS.read().unwrap_or_else(|e| e.into_inner());
    if let Some(cells) = known.as_ref().and_then(|map| map.get(&entry).copied()) {
        return cells;
    }
    drop(known);
    let mut map = EXTRA_SLOT_CELLS.write().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(Default::default)
        .entry(entry)
        .or_insert_with(new_cells)
}

fn depth_view_locked(key: ViewKey) -> usize {
    let known = EXTRA_DEPTH_VIEWS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|map| map.get(&key).copied());
    known.unwrap_or_else(|| {
        let mut map = EXTRA_DEPTH_VIEWS.write().unwrap_or_else(|e| e.into_inner());
        *map.get_or_insert_with(Default::default)
            .entry(key)
            .or_insert_with(new_view)
    })
}

#[derive(Default, Clone, Copy)]
struct WordHasher(u64);

impl Hasher for WordHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(29) ^ word).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    }

    fn write_usize(&mut self, word: usize) {
        self.write_u64(word as u64);
    }
}

type WordHash = std::hash::BuildHasherDefault<WordHasher>;

fn word_hash(key: impl Hash) -> u64 {
    WordHash::default().hash_one(key)
}

const SHARDS: usize = 64;

fn shard(hash: u64) -> usize {
    (hash >> 58) as usize % SHARDS
}

#[repr(align(128))]
struct Shard<K, V>(RwLock<Option<HashMap<K, V, WordHash>>>);

impl<K: Copy + Eq + Hash, V: Copy> Shard<K, V> {
    const fn new() -> Shard<K, V> {
        Shard(RwLock::new(None))
    }

    fn get(&self, key: K) -> Option<V> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()?
            .get(&key)
            .copied()
    }

    fn get_or_make(&self, key: K, make: impl FnOnce() -> V) -> V {
        if let Some(value) = self.get(key) {
            return value;
        }
        let mut map = self.0.write().unwrap_or_else(|e| e.into_inner());
        *map.get_or_insert_with(Default::default)
            .entry(key)
            .or_insert_with(make)
    }
}

static SLOT_SHARDS: [Shard<usize, &'static SlotCells>; SHARDS] = [const { Shard::new() }; SHARDS];

static VIEW_SHARDS: [Shard<ViewKey, usize>; SHARDS] = [const { Shard::new() }; SHARDS];

const SLOT_WAYS: usize = 256;
const VIEW_WAYS: usize = 64;

struct ThreadCaches {
    slots: [Cell<(usize, Option<&'static SlotCells>)>; SLOT_WAYS],
    views: [Cell<(ViewKey, usize)>; VIEW_WAYS],
    hits: Cell<u32>,
}

const COUNT_BATCH: u32 = 256;

impl ThreadCaches {
    const fn new() -> ThreadCaches {
        ThreadCaches {
            slots: [const { Cell::new((0, None)) }; SLOT_WAYS],
            views: [const { Cell::new(((0, 0, 0), 0)) }; VIEW_WAYS],
            hits: Cell::new(0),
        }
    }

    fn hit(&self) {
        let hits = self.hits.get() + 1;
        if hits == COUNT_BATCH {
            record_lean::count(Count::SubrenderHit, u64::from(COUNT_BATCH));
            self.hits.set(0);
        } else {
            self.hits.set(hits);
        }
    }
}

thread_local! {
    static CACHES: ThreadCaches = const { ThreadCaches::new() };
}

fn slot_cells_lean(entry: usize) -> &'static SlotCells {
    let hash = word_hash(entry);
    CACHES.with(|caches| {
        let way = &caches.slots[(hash >> 8) as usize % SLOT_WAYS];
        if let (key, Some(cells)) = way.get()
            && key == entry
        {
            caches.hit();
            return cells;
        }
        let cells = SLOT_SHARDS[shard(hash)].get_or_make(entry, new_cells);
        way.set((entry, Some(cells)));
        record_lean::count(Count::SubrenderMiss, 1);
        cells
    })
}

fn depth_view_lean(key: ViewKey) -> usize {
    let hash = word_hash(key);
    CACHES.with(|caches| {
        let way = &caches.views[(hash >> 8) as usize % VIEW_WAYS];
        let (known, view) = way.get();
        if known == key && view != 0 {
            caches.hit();
            return view;
        }
        let view = VIEW_SHARDS[shard(hash)].get_or_make(key, new_view);
        way.set((key, view));
        record_lean::count(Count::SubrenderMiss, 1);
        view
    })
}
