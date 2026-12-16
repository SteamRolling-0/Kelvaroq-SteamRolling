// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::enabled;
use crate::memory::buffer_objects::{Object, Sent};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Totals {
    pub bytes: u64,
    pub same: u64,
    pub compared: u64,
}

#[derive(Default)]
struct History {
    last: HashMap<usize, Vec<u64>>,
    totals: Totals,
}

static HISTORY: LazyLock<Mutex<History>> = LazyLock::new(Default::default);

const PAGE: usize = 4096;

fn fingerprint(bytes: &[u8]) -> u64 {
    let (words, tail) = bytes.as_chunks::<8>();
    let mut hash = (bytes.len() as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    for &word in words {
        hash = (hash ^ u64::from_le_bytes(word))
            .wrapping_mul(0x9e37_79b1_85eb_ca87)
            .rotate_left(27);
    }
    let mut last = [0; 8];
    last[..tail.len()].copy_from_slice(tail);
    hash ^ u64::from_le_bytes(last)
}

impl History {
    fn upload(&mut self, id: usize, start: usize, why: Sent, bytes: &[u8]) {
        let hashes = self.last.entry(id).or_default();
        let close = matches!(why, Sent::Close);
        if close {
            self.totals.bytes += bytes.len() as u64;
        }
        let mut at = 0;
        let mut index = 0;
        while at < bytes.len() {
            let end = bytes.len().min(at + PAGE - (start + at) % PAGE);
            let hash = fingerprint(&bytes[at..end]);
            if let Some(old) = hashes.get_mut(index) {
                if close {
                    self.totals.compared += 1;
                    self.totals.same += u64::from(*old == hash);
                }
                *old = hash;
            } else {
                hashes.push(hash);
            }
            at = end;
            index += 1;
        }
        hashes.truncate(index);
    }
}

#[inline]
pub(crate) fn sent(object: &Object, why: Sent, bytes: &[u8]) {
    if enabled() {
        HISTORY.lock().unwrap_or_else(|e| e.into_inner()).upload(
            std::ptr::from_ref(object) as usize,
            object.start,
            why,
            bytes,
        );
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        if enabled() {
            HISTORY
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last
                .remove(&(std::ptr::from_ref(self) as usize));
        }
    }
}

pub(super) fn drain() -> Totals {
    std::mem::take(&mut HISTORY.lock().unwrap_or_else(|e| e.into_inner()).totals)
}
