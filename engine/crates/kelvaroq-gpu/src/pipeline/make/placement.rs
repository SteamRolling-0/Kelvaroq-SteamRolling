// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::System::Threading::GetCurrentThreadId;

use super::Pending;
use crate::platform::processors::{self, Worker};

thread_local! {
    static PREFERS: Cell<bool> = const { Cell::new(false) };
}

static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(super) fn prefers(in_world: bool, asked: bool) -> bool {
    in_world && !asked
}

pub(super) fn worker_takes(p: &Pending, asked: bool) {
    let Some(sets) = processors::efficient_for(Worker::Pipelines) else {
        return;
    };
    if prefers(super::background::phases_were_built(), asked) {
        p.maker.store(unsafe { GetCurrentThreadId() }, Ordering::SeqCst);
        if processors::select_for_current_thread(Some(sets)) {
            PREFERS.set(true);
            COUNTS[0].fetch_add(1, Ordering::Relaxed);
        }
        if p.asked.load(Ordering::SeqCst) != u64::MAX {
            anywhere();
        }
    } else if PREFERS.get() {
        anywhere();
    }
}

pub(super) fn worker_leaves(p: &Pending) {
    if PREFERS.get() {
        let me = unsafe { GetCurrentThreadId() };
        let _ = p.maker.compare_exchange(me, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

fn anywhere() {
    if processors::select_for_current_thread(None) {
        PREFERS.set(false);
    }
}

pub(super) fn lift(p: &Pending) {
    if processors::efficient_for(Worker::Pipelines).is_none() {
        return;
    }
    let maker = p.maker.load(Ordering::SeqCst);
    if maker != 0 && processors::clear_for_thread(maker) {
        COUNTS[1].fetch_add(1, Ordering::Relaxed);
    }
}

pub(super) fn said() -> String {
    if processors::efficient_for(Worker::Pipelines).is_none() {
        return String::new();
    }
    let [made, lifted] = COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed));
    format!(
        "; on the efficient cores by preference {made} since the start, lifted for a draw {lifted} \
         (KELVAROQ_ECORE_BACKGROUND)"
    )
}
