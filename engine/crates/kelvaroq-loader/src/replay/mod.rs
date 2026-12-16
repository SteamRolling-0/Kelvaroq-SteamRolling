// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod prologue;
mod run;
mod settings;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::callhook::emit::Asm;
use crate::detour::{DetourError, detour};
use run::{Record, kvloader_replay_gate};
pub use settings::{MAX_ADDED, replay_bytes, replay_dirty, replay_for};

const STUB: usize = 32;

static RECORDS: Mutex<Vec<&'static Record>> = Mutex::new(Vec::new());

pub fn replayed() -> usize {
    let records = RECORDS.lock().unwrap_or_else(PoisonError::into_inner);
    records.iter().map(|record| record.replays.load(Ordering::Relaxed)).sum()
}

fn stub(record: &'static Record) -> Asm {
    let gate = kvloader_replay_gate as unsafe extern "C" fn() as usize;
    let mut code = Asm::default();
    code.enter_with(std::ptr::from_ref(record) as u64, gate as u64);
    code
}

/// # Safety
/// Each range is a whole function of mapped code that no thread runs, and [`replay_bytes`] is
/// set before any of them is called.
pub unsafe fn replay_install(functions: &[(usize, usize, u32)]) -> Vec<(usize, DetourError)> {
    if functions.is_empty() {
        return Vec::new();
    }
    let records: Vec<&'static Record> = functions
        .iter()
        .map(|&(_, _, dirty)| &*Box::leak(Box::new(Record { original: AtomicUsize::new(0), dirty, replays: AtomicUsize::new(0) })))
        .collect();
    RECORDS.lock().unwrap_or_else(PoisonError::into_inner).extend(&records);
    let block = crate::tls::executable_block(STUB * functions.len(), |bytes| {
        bytes.fill(0xCC);
        for (room, &record) in bytes.chunks_exact_mut(STUB).zip(&records) {
            let code = stub(record);
            room[..code.code().len()].copy_from_slice(code.code());
        }
    });
    let Ok(block) = block else {
        return functions.iter().map(|&(start, _, _)| (start, DetourError::NoRoom(start))).collect();
    };
    let mut refused = Vec::new();
    for (k, (&(start, end, _), record)) in functions.iter().zip(&records).enumerate() {
        if let Err(e) = unsafe { detour_found(start, end, block + k * STUB, &record.original) } {
            refused.push((start, e));
        }
    }
    refused
}

/// # Safety
/// As `crate::detour::detour`, the displaced bytes being chosen here.
pub unsafe fn detour_found(target: usize, end: usize, hook: usize, original: &AtomicUsize) -> Result<(), DetourError> {
    let code = unsafe { std::slice::from_raw_parts(target as *const u8, end.saturating_sub(target)) };
    let Some(found) = prologue::read(code, target) else {
        return Err(DetourError::OtherCode(target));
    };
    unsafe { detour(target, &found.bytes, &found.relative, hook, original) }
}
