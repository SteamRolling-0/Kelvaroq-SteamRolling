// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::mem::offset_of;
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU64, AtomicUsize, Ordering};

pub const MAX_ADDED: usize = 16;

#[repr(C)]
pub(super) struct Place {
    slot_offset: AtomicUsize,
    flag_at: AtomicUsize,
    index_at: AtomicUsize,
}

pub(super) static PLACE: Place =
    Place { slot_offset: AtomicUsize::new(0), flag_at: AtomicUsize::new(0), index_at: AtomicUsize::new(0) };
const _: () = assert!(offset_of!(Place, slot_offset) == 0 && offset_of!(Place, flag_at) == 8);

static ADDED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static ADDED_COUNT: AtomicUsize = AtomicUsize::new(0);
static DIRTY: AtomicPtr<[usize; 3]> = AtomicPtr::new(std::ptr::null_mut());

pub fn replay_bytes(tls_index: u32, flag_at: usize, index_at: usize) {
    PLACE.flag_at.store(flag_at, Ordering::Relaxed);
    PLACE.index_at.store(index_at, Ordering::Relaxed);
    PLACE.slot_offset.store(8 * tls_index as usize, Ordering::Release);
}

pub fn replay_for(index_bytes: &[u8]) {
    let kept = index_bytes.len().min(MAX_ADDED);
    let mut packed = [0u8; MAX_ADDED];
    packed[..kept].copy_from_slice(&index_bytes[..kept]);
    let (words, _) = packed.as_chunks::<8>();
    for (word, eight) in ADDED.iter().zip(words) {
        word.store(u64::from_le_bytes(*eight), Ordering::Relaxed);
    }
    ADDED_COUNT.store(kept, Ordering::Release);
}

pub fn replay_dirty(rows: [usize; 3]) {
    DIRTY.store(Box::into_raw(Box::new(rows)), Ordering::Release);
}

#[derive(Clone, Copy)]
pub(super) struct Added {
    bytes: [u8; MAX_ADDED],
    len: usize,
}

impl Added {
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

pub(super) fn added() -> Added {
    let len = ADDED_COUNT.load(Ordering::Acquire).min(MAX_ADDED);
    let words = ADDED.each_ref().map(|word| word.load(Ordering::Relaxed));
    Added { bytes: std::array::from_fn(|k| (words[k / 8] >> (8 * (k % 8))) as u8), len }
}

pub(super) fn dirty_rows() -> impl Iterator<Item = usize> {
    let rows = unsafe { DIRTY.load(Ordering::Acquire).as_ref() }.copied().unwrap_or_default();
    rows.into_iter().filter(|&row| row != 0)
}

pub(super) fn bytes_of_this_thread() -> Option<(&'static AtomicU8, &'static AtomicU8)> {
    let index = (PLACE.slot_offset.load(Ordering::Acquire) / 8) as u32;
    let block = crate::tls::block_of(index)?;
    let byte = |offset: &AtomicUsize| {
        let at = block + offset.load(Ordering::Relaxed);
        unsafe { &*(at as *const AtomicU8) }
    };
    Some((byte(&PLACE.flag_at), byte(&PLACE.index_at)))
}
