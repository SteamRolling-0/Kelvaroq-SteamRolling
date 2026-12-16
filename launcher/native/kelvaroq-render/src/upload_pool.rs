// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

const MIN: u64 = 64 << 10;

pub fn class(bytes: u64) -> u64 {
    let b = bytes.max(MIN);
    let top = 63 - b.leading_zeros();
    let step = 1u64 << top.saturating_sub(2);
    b.div_ceil(step).saturating_mul(step)
}

pub struct Pool<T> {
    free: BTreeMap<u64, Vec<T>>,
    bytes: u64,
    limit: u64,
}

impl<T> Pool<T> {
    pub const fn new(limit: u64) -> Self {
        Self {
            free: BTreeMap::new(),
            bytes: 0,
            limit,
        }
    }

    pub fn take(&mut self, bytes: u64) -> Option<T> {
        let class = class(bytes);
        let list = self.free.get_mut(&class)?;
        let item = list.pop()?;
        if list.is_empty() {
            self.free.remove(&class);
        }
        self.bytes -= class;
        Some(item)
    }

    pub fn give(&mut self, capacity: u64, item: T) -> Option<T> {
        if capacity != class(capacity) || self.bytes.saturating_add(capacity) > self.limit {
            return Some(item);
        }
        self.bytes += capacity;
        self.free.entry(capacity).or_default().push(item);
        None
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn set_limit(&mut self, limit: u64) -> Vec<T> {
        self.limit = limit;
        let mut out = Vec::new();
        while self.bytes > self.limit {
            let Some(mut entry) = self.free.last_entry() else {
                break;
            };
            let class = *entry.key();
            if let Some(item) = entry.get_mut().pop() {
                self.bytes -= class;
                out.push(item);
            }
            if entry.get().is_empty() {
                entry.remove();
            }
        }
        out
    }
}
