// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouse {
    pub pending: [i32; 2],
    pub taken: [i64; 2],
    pub per_count: [f32; 2],
    pub live: bool,
}

static MOUSE_SOURCE: OnceLock<fn() -> Option<Mouse>> = OnceLock::new();

pub fn set_mouse_source(source: fn() -> Option<Mouse>) {
    let _ = MOUSE_SOURCE.set(source);
}

pub(super) fn mouse() -> Option<Mouse> {
    MOUSE_SOURCE.get().and_then(|read| read())
}

static WANTED: AtomicBool = AtomicBool::new(false);

pub fn wanted() -> bool {
    WANTED.load(Relaxed)
}

pub(super) fn want(on: bool) {
    WANTED.store(on, Relaxed);
}

static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

fn micros(at: Instant) -> u64 {
    at.saturating_duration_since(*EPOCH).as_micros() as u64
}

static STICK: AtomicU64 = AtomicU64::new(0);
static STICK_AT: AtomicU64 = AtomicU64::new(0);

pub fn stick(x: f32, y: f32) {
    if !wanted() {
        return;
    }
    STICK.store(
        u64::from(x.to_bits()) | u64::from(y.to_bits()) << 32,
        Relaxed,
    );
    STICK_AT.store(micros(Instant::now()).max(1), Relaxed);
}

const STICK_FRESH: Duration = Duration::from_millis(100);

pub(super) fn stick_at(now: Instant) -> Option<[f32; 2]> {
    let at = STICK_AT.load(Relaxed);
    if at == 0 || micros(now).saturating_sub(at) > STICK_FRESH.as_micros() as u64 {
        return None;
    }
    let bits = STICK.load(Relaxed);
    Some([
        f32::from_bits(bits as u32),
        f32::from_bits((bits >> 32) as u32),
    ])
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark {
    pub(crate) at: Instant,
    pub(crate) mouse: Option<Mouse>,
    pub(crate) stick: Option<[f32; 2]>,
}

pub(crate) fn mark() -> Mark {
    let at = Instant::now();
    Mark {
        at,
        mouse: mouse(),
        stick: stick_at(at),
    }
}
