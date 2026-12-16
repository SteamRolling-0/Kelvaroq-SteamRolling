// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod near;
mod redirect;

use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) use near::{BlockError, alloc_near_bytes, alloc_near_page, executable_block, reprotect, seal, while_writable};
pub(crate) use redirect::redirect;

static TITLE_TLS: AtomicU64 = AtomicU64::new(0);
const KNOWN: u64 = 1 << 63;
const SIZE_MASK: u64 = (1 << 31) - 1;

pub fn title_tls_index() -> Option<u32> {
    let facts = TITLE_TLS.load(Ordering::Acquire);
    (facts & KNOWN != 0).then_some(facts as u32)
}

pub(crate) fn title_tls_size() -> usize {
    (TITLE_TLS.load(Ordering::Acquire) >> 32 & SIZE_MASK) as usize
}

pub(crate) fn this_thread_block() -> Option<usize> {
    block_of(title_tls_index()?)
}

pub(crate) fn block_of(index: u32) -> Option<usize> {
    let slots: *const usize;
    unsafe { std::arch::asm!("mov {slots}, gs:[0x58]", slots = out(reg) slots, options(nostack, readonly, preserves_flags)) };
    let block = (!slots.is_null()).then(|| unsafe { slots.add(index as usize).read() })?;
    (block != 0).then_some(block)
}

fn remember(index: u32, size: usize) {
    let size = (size as u64).min(SIZE_MASK);
    TITLE_TLS.store(KNOWN | size << 32 | u64::from(index), Ordering::Release);
}
