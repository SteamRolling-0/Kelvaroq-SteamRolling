// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::Queued;
use crate::host::CopyLent;

pub(super) const MOST: usize = 1 << 14;

static GATHERED: Mutex<Vec<Queued>> = Mutex::new(Vec::new());

thread_local! {
    static COPIES: Cell<Vec<CopyLent<'static>>> = const { Cell::new(Vec::new()) };
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FEED_SEND_ROOM").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "fed heap: a send's vectors {} (KELVAROQ_FEED_SEND_ROOM)",
            if on { "are kept for the next send" } else { "are made at each send" }
        );
        on
    })
}

pub(super) fn gathered() -> Vec<Queued> {
    if !on() {
        return Vec::new();
    }
    std::mem::take(&mut *GATHERED.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(super) fn give_gathered(mut sent: Vec<Queued>) {
    if !on() || sent.capacity() > MOST {
        return;
    }
    sent.clear();
    let mut kept = GATHERED.lock().unwrap_or_else(PoisonError::into_inner);
    if sent.capacity() > kept.capacity() {
        *kept = sent;
    }
}

pub(super) fn copies<'a>() -> Vec<CopyLent<'a>> {
    if !on() {
        return Vec::new();
    }
    emptied(COPIES.take())
}

pub(super) fn give_copies(sent: Vec<CopyLent<'_>>) {
    if on() && sent.capacity() <= MOST {
        COPIES.set(emptied(sent));
    }
}

fn emptied<T, U>(mut v: Vec<T>) -> Vec<U> {
    v.clear();
    v.into_iter()
        .map(|_| -> U { unreachable!("an emptied vector") })
        .collect()
}
