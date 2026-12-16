// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::host::vendor_profile::{self, Lever};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Binding {
    Built,
    Empty,
    Dropped,
}

pub(super) fn choose(
    title: Option<u64>,
    built: bool,
    inside: impl FnOnce(u64) -> bool,
    armed: bool,
) -> Binding {
    if built {
        return Binding::Built;
    }
    match title {
        Some(at) if armed && at != 0 && inside(at) => Binding::Dropped,
        _ => Binding::Empty,
    }
}

pub(super) fn within<B>(blocks: &BTreeMap<u64, B>, bytes: impl Fn(&B) -> u64, at: u64) -> bool {
    blocks
        .range(..=at)
        .next_back()
        .is_some_and(|(&first, block)| at - first < bytes(block))
}

pub(super) fn walk_dropped(heap: bool, queries: bool, armed: bool) -> bool {
    armed && queries && !heap
}

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let switch = Lever::RtDropUnbuilt.switch();
        let value = std::env::var(switch).ok();
        let on = on_for(value.as_deref(), vendor_profile::vendor());
        tracing::info!(
            on,
            "host ray tracing: a structure view over a top level not built yet {} ({switch}=0 or 1 \
             sets it on every card)",
            if on {
                "drops its dispatch"
            } else {
                "binds the empty top level"
            }
        );
        on
    })
}

pub(super) fn on_for(value: Option<&str>, vendor: u32) -> bool {
    vendor_profile::state(Lever::RtDropUnbuilt, value, vendor) == Some(true)
}

static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(super) fn dropped(hash: &str, at: u64, what: &'static str) {
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.iter().any(|h| h == hash) {
        return;
    }
    said.push(hash.to_owned());
    drop(said);
    tracing::warn!(
        hash,
        at = format_args!("{at:#x}"),
        "host ray tracing: the dispatches of this program over {what} are dropped ({}=0 runs them)",
        Lever::RtDropUnbuilt.switch()
    );
}

const WAITING_MOST: usize = 64;

static WAITING: Mutex<Vec<(u64, u64, String)>> = Mutex::new(Vec::new());

static ANY_WAITING: AtomicBool = AtomicBool::new(false);

pub(super) fn waits(at: u64, hash: &str) {
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(top) = waiting.iter_mut().find(|w| w.0 == at) {
        top.1 += 1;
    } else if waiting.len() < WAITING_MOST {
        waiting.push((at, 1, hash.to_owned()));
        ANY_WAITING.store(true, Ordering::Release);
    }
}

pub(super) fn built(at: u64) {
    if !ANY_WAITING.load(Ordering::Acquire) {
        return;
    }
    let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(k) = waiting.iter().position(|w| w.0 == at) else {
        return;
    };
    let (_, dispatches, first) = waiting.swap_remove(k);
    ANY_WAITING.store(!waiting.is_empty(), Ordering::Release);
    drop(waiting);
    tracing::info!(
        at = format_args!("{at:#x}"),
        dispatches,
        first = %first,
        "host ray tracing: a top level is built; the dispatches over it run again"
    );
}
