// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};

use super::Shader;

const STRIPES: usize = 256;

static LOCKS: [Mutex<()>; STRIPES] = [const { Mutex::new(()) }; STRIPES];

static HELD: AtomicU64 = AtomicU64::new(0);
static WAITED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = mode_of(std::env::var("KELVAROQ_SHADER_GATE").ok().as_deref());
        tracing::info!(
            on,
            "pipelines: creations that share a program reach the driver one at a time (KELVAROQ_SHADER_GATE, =0 off)"
        );
        on
    })
}

fn mode_of(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

thread_local! {
    static FAMILY: RefCell<Option<Vec<u16>>> = const { RefCell::new(None) };
    static HOLDING: Cell<bool> = const { Cell::new(false) };
}

fn stripe(hash: &str) -> u16 {
    let h = hash.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    (h % STRIPES as u64) as u16
}

fn stripes<'a>(hashes: impl IntoIterator<Item = &'a str>) -> Vec<u16> {
    let mut out: Vec<u16> = hashes.into_iter().map(stripe).collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub(crate) struct Scope {
    previous: Option<Vec<u16>>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        let previous = self.previous.take();
        FAMILY.with_borrow_mut(|f| *f = previous);
    }
}

pub(crate) fn scope(shaders: &[Arc<Shader>]) -> Scope {
    scope_hashes(shaders.iter().map(|s| s.hash.as_str()))
}

pub(crate) fn scope_hashes<'a>(hashes: impl IntoIterator<Item = &'a str>) -> Scope {
    let family = on().then(|| stripes(hashes));
    let previous = FAMILY.with_borrow_mut(|f| std::mem::replace(f, family));
    Scope { previous }
}

pub(crate) struct Held {
    _guards: Vec<MutexGuard<'static, ()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        HOLDING.set(false);
    }
}

fn lock(stripes: &[u16]) -> Option<Held> {
    if stripes.is_empty() || HOLDING.get() {
        return None;
    }
    let mut waited = false;
    let guards: Vec<MutexGuard<'static, ()>> = stripes
        .iter()
        .map(|&i| {
            let lock = &LOCKS[usize::from(i)];
            match lock.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    waited = true;
                    lock.lock().unwrap_or_else(|e| e.into_inner())
                }
            }
        })
        .collect();
    HOLDING.set(true);
    HELD.fetch_add(1, Relaxed);
    if waited && WAITED.fetch_add(1, Relaxed) == 0 {
        note_first_wait();
    }
    Some(Held { _guards: guards })
}

fn note_first_wait() {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            "pipelines: a creation waited for another one sharing a program (KELVAROQ_SHADER_GATE)"
        );
    }
}

pub(crate) fn hold() -> Option<Held> {
    let family = FAMILY.with_borrow(|f| f.clone())?;
    lock(&family)
}

pub(crate) fn release<T>(shaders: &[Arc<Shader>], value: T) {
    release_hashes(shaders.iter().map(|s| s.hash.as_str()), value);
}

pub(crate) fn release_hashes<'a, T>(hashes: impl IntoIterator<Item = &'a str>, value: T) {
    let _held = if on() { lock(&stripes(hashes)) } else { None };
    drop(value);
}

#[cfg(test)]
pub(crate) fn counts() -> (u64, u64) {
    (HELD.load(Relaxed), WAITED.load(Relaxed))
}
