// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};

const KNOWN_BUILD: [u8; 8] = [0xB9, 0x9F, 0x87, 0x6B, 0x74, 0xD4, 0xA7, 0x7F];

const HEARTBEAT_OFFSET: usize = 0x71B_6338;

pub fn watchdog_heartbeat(base: usize, hash: &blake3::Hash) -> Option<usize> {
    if !hash.as_bytes().starts_with(&KNOWN_BUILD) {
        return None;
    }
    if sites_read(std::env::var_os("KELVAROQ_WATCHDOG_SITES").as_deref()) {
        KILLS_IN.store(base, Ordering::Release);
    }
    Some(base + HEARTBEAT_OFFSET)
}

const KILL_SITES: [usize; 2] = [0x2215c35, 0x2215da9];

static KILLS_IN: AtomicUsize = AtomicUsize::new(0);

fn sites_read(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

pub(crate) fn watchdog_kill_at(at: usize, code: &[u8]) -> bool {
    let base = KILLS_IN.load(Ordering::Acquire);
    base != 0
        && at
            .checked_sub(base)
            .is_some_and(|rva| KILL_SITES.contains(&rva))
        && kill_instruction(code)
}

fn kill_instruction(code: &[u8]) -> bool {
    const STORE: [u8; 11] = [0xC7, 0x04, 0x25, 0, 0, 0, 0, 0, 0, 0, 0];
    code.strip_prefix(&STORE[..])
        .is_some_and(|rest| rest.starts_with(&[0xCC]) || rest.starts_with(&[0x31, 0xC0, 0xCC]))
}

#[cfg(test)]
pub(crate) fn note_kills_at(base: usize) {
    KILLS_IN.store(base, Ordering::Release);
}
