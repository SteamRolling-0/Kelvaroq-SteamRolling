// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, MutexGuard};

pub struct Counters<const N: usize> {
    slots: [AtomicU64; N],
}

impl<const N: usize> Counters<N> {
    pub const fn new() -> Counters<N> {
        Counters { slots: [const { AtomicU64::new(0) }; N] }
    }

    #[inline]
    pub fn add(&self, slot: usize, n: u64) {
        self.slots[slot].fetch_add(n, Relaxed);
    }

    #[inline]
    pub fn bump(&self, slot: usize) -> u64 {
        self.slots[slot].fetch_add(1, Relaxed)
    }

    #[inline]
    pub fn sub(&self, slot: usize, n: u64) {
        self.slots[slot].fetch_sub(n, Relaxed);
    }

    #[inline]
    pub fn raise(&self, slot: usize, n: u64) {
        self.slots[slot].fetch_max(n, Relaxed);
    }

    #[inline]
    pub fn get(&self, slot: usize) -> u64 {
        self.slots[slot].load(Relaxed)
    }

    #[inline]
    pub fn take(&self, slot: usize) -> u64 {
        self.slots[slot].swap(0, Relaxed)
    }

    pub fn read_all(&self) -> [u64; N] {
        self.slots.each_ref().map(|slot| slot.load(Relaxed))
    }

    pub fn take_all(&self) -> [u64; N] {
        self.slots.each_ref().map(|slot| slot.swap(0, Relaxed))
    }
}

impl<const N: usize> Default for Counters<N> {
    fn default() -> Counters<N> {
        Counters::new()
    }
}

pub struct Spread {
    sums: Counters<3>,
}

impl Spread {
    pub const fn new() -> Spread {
        Spread { sums: Counters::new() }
    }

    #[inline]
    pub fn record(&self, value: u64) {
        self.sums.add(0, 1);
        self.sums.add(1, value);
        self.sums.raise(2, value);
    }

    pub fn take(&self) -> [u64; 3] {
        self.sums.take_all()
    }
}

impl Default for Spread {
    fn default() -> Spread {
        Spread::new()
    }
}

pub struct Tally<K, V> {
    table: Mutex<Option<HashMap<K, V>>>,
}

impl<K: Eq + Hash, V> Tally<K, V> {
    pub const fn new() -> Tally<K, V> {
        Tally { table: Mutex::new(None) }
    }

    pub fn update_with(&self, key: K, first: impl FnOnce() -> V, change: impl FnOnce(&mut V)) {
        change(self.lock().get_or_insert_with(HashMap::new).entry(key).or_insert_with(first));
    }

    pub fn with<R>(&self, look: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
        look(self.lock().get_or_insert_with(HashMap::new))
    }

    pub fn take(&self) -> HashMap<K, V> {
        self.lock().take().unwrap_or_default()
    }

    pub fn take_heaviest<W: Ord>(&self, mut weight: impl FnMut(&K, &V) -> W) -> Vec<(K, V)> {
        let mut all: Vec<(K, V)> = self.take().into_iter().collect();
        all.sort_by_key(|(key, sums)| std::cmp::Reverse(weight(key, sums)));
        all
    }

    fn lock(&self) -> MutexGuard<'_, Option<HashMap<K, V>>> {
        self.table.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl<K: Eq + Hash, V: Default> Tally<K, V> {
    pub fn update(&self, key: K, change: impl FnOnce(&mut V)) {
        self.update_with(key, V::default, change);
    }
}

impl<K: Eq + Hash, V> Default for Tally<K, V> {
    fn default() -> Tally<K, V> {
        Tally::new()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PerFrame(pub f64);

impl PerFrame {
    #[inline]
    pub fn of(self, n: u64) -> f64 {
        n as f64 / self.0
    }

    #[inline]
    pub fn ms(self, us: u64) -> f64 {
        us as f64 / 1e3 / self.0
    }
}
