// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod task_graph;

use kelvaroq_hle::device::fence::title_wait;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy)]
#[repr(C)]
struct Comparison {
    context: usize,
    compare: usize,
}

impl Comparison {
    fn is_default(&self, expected: usize) -> bool {
        expected != 0 && self.context == 0 && self.compare == expected
    }
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static COMPARE: AtomicUsize = AtomicUsize::new(0);

type GuestWait = unsafe extern "system" fn(*const c_void, u64, *const Comparison, u8) -> usize;

unsafe extern "system" fn wait(
    fence: *const c_void,
    target: u64,
    desc: *const Comparison,
    mode: u8,
) -> usize {
    let original: GuestWait = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    unsafe {
        dispatch(
            fence,
            target,
            desc,
            mode,
            COMPARE.load(Ordering::Acquire),
            original,
        )
    }
}

unsafe fn dispatch(
    fence: *const c_void,
    target: u64,
    desc: *const Comparison,
    mode: u8,
    expected: usize,
    original: GuestWait,
) -> usize {
    let poll = || unsafe { original(fence, target, desc, mode) };
    if !desc.is_null() && unsafe { desc.read_unaligned() }.is_default(expected) {
        unsafe { title_wait::wait_then_poll(fence, target, poll) }
    } else {
        poll()
    }
}

pub(crate) fn install(hash: &str, base: usize) {
    task_graph::install(hash, base);
    if !title_wait::enabled() {
        return;
    }
    let Some((entry, compare)) =
        kelvaroq_game::hooks::find_build_hooks(hash).and_then(|h| h.fence_wait)
    else {
        return;
    };
    COMPARE.store(base + compare, Ordering::Release);
    if let Err(e) = unsafe {
        kelvaroq_loader::detour(
            base + entry.rva,
            entry.entry,
            entry.rip_relative,
            wait as *const () as usize,
            &ORIGINAL,
        )
    } {
        tracing::warn!("fence: guest wait hook not installed: {e}");
    }
}
