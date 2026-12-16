// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

use super::table::MOST;

pub(crate) const STALL: u64 = 100_000;

const ROW: u64 = 48;
const ROW_NOW: u64 = 4;
const ROW_BEFORE: u64 = 0xC;

pub(crate) struct Bank {
    live: [AtomicU32; MOST],
    latched: [AtomicU32; MOST],
    now: [AtomicU32; MOST],
    before: [AtomicU32; MOST],
    reach: AtomicUsize,
    set: Mutex<Vec<u16>>,
}

pub(crate) fn further(a: f32, b: f32) -> f32 {
    if b.abs() > a.abs() { b } else { a }
}

fn get(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}

fn put(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Relaxed);
}

impl Bank {
    pub(crate) const fn new() -> Bank {
        Bank {
            live: [const { AtomicU32::new(0) }; MOST],
            latched: [const { AtomicU32::new(0) }; MOST],
            now: [const { AtomicU32::new(0) }; MOST],
            before: [const { AtomicU32::new(0) }; MOST],
            reach: AtomicUsize::new(0),
            set: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn publish(&self, values: &[(u16, f32)]) {
        let mut set = self.set.lock().unwrap_or_else(|e| e.into_inner());
        let mut merged: Vec<(u16, f32)> = Vec::with_capacity(values.len());
        for &(i, v) in values {
            if usize::from(i) >= MOST || !v.is_finite() {
                continue;
            }
            match merged.iter_mut().find(|(j, _)| *j == i) {
                Some((_, w)) => *w = further(*w, v),
                None => merged.push((i, v)),
            }
        }
        for &i in set.iter() {
            if !merged.iter().any(|(j, _)| *j == i) {
                put(&self.live[usize::from(i)], 0.0);
            }
        }
        for &(i, v) in &merged {
            let i = usize::from(i);
            put(&self.live[i], v);
            put(&self.latched[i], further(get(&self.latched[i]), v));
            self.reach.fetch_max(i + 1, Relaxed);
        }
        *set = merged
            .into_iter()
            .filter(|(_, v)| *v != 0.0)
            .map(|(i, _)| i)
            .collect();
    }

    pub(crate) fn clear(&self) {
        self.set.lock().unwrap_or_else(|e| e.into_inner()).clear();
        for i in 0..self.reach.load(Relaxed) {
            for a in [
                &self.live[i],
                &self.latched[i],
                &self.now[i],
                &self.before[i],
            ] {
                put(a, 0.0);
            }
        }
    }

    pub(crate) fn tick(&self) {
        for i in 0..self.reach.load(Relaxed) {
            let live = get(&self.live[i]);
            let latched = get(&self.latched[i]);
            put(&self.before[i], get(&self.now[i]));
            put(&self.now[i], further(live, latched));
            put(&self.latched[i], live);
        }
    }

    pub(crate) fn now(&self, index: usize) -> f32 {
        self.now.get(index).map_or(0.0, get)
    }

    pub(crate) fn before(&self, index: usize) -> f32 {
        self.before.get(index).map_or(0.0, get)
    }
}

pub(crate) struct View {
    base: AtomicU64,
    len: AtomicUsize,
    size: AtomicU64,
    state_at: AtomicU64,
}

impl View {
    pub(crate) const fn new() -> View {
        View {
            base: AtomicU64::new(0),
            len: AtomicUsize::new(0),
            size: AtomicU64::new(1),
            state_at: AtomicU64::new(0),
        }
    }

    pub(crate) fn set(&self, base: u64, len: usize, size: u64, state_at: u64) {
        self.len.store(0, Relaxed);
        self.base.store(base, Relaxed);
        self.size.store(size.max(1), Relaxed);
        self.state_at.store(state_at, Relaxed);
        self.len.store(len.min(MOST), Relaxed);
    }

    pub(crate) fn index_of_state(&self, state: u64) -> Option<usize> {
        let len = self.len.load(Relaxed);
        let base = self.base.load(Relaxed);
        if len == 0 || base == 0 {
            return None;
        }
        let offset = state
            .checked_sub(self.state_at.load(Relaxed))?
            .checked_sub(base)?;
        let size = self.size.load(Relaxed);
        (offset % size == 0)
            .then_some(offset / size)
            .map(|i| i as usize)
            .filter(|&i| i < len)
    }
}

pub(crate) static BANK: Bank = Bank::new();
pub(crate) static VIEW: View = View::new();
pub(crate) static SERVING: AtomicBool = AtomicBool::new(false);
pub(crate) static OPEN: AtomicBool =
    AtomicBool::new(crate::settings::profile_text::NATIVE_KBM_DEFAULT);

pub(crate) fn active() -> bool {
    OPEN.load(Relaxed) && SERVING.load(Relaxed)
}
pub(crate) static LAST_TICK_US: AtomicU64 = AtomicU64::new(0);

pub(crate) fn ours_now(state: u64) -> Option<f32> {
    if !active() {
        return None;
    }
    let v = BANK.now(VIEW.index_of_state(state)?);
    (v != 0.0).then_some(v)
}

pub(crate) fn ours_before(state: u64) -> Option<f32> {
    if !active() {
        return None;
    }
    let v = BANK.before(VIEW.index_of_state(state)?);
    (v != 0.0).then_some(v)
}

pub(crate) struct Readers {
    pub filter: unsafe extern "win64" fn(*const u8, f32, u32) -> f32,
    pub no_row: u64,
}

pub(crate) static READERS: std::sync::OnceLock<Readers> = std::sync::OnceLock::new();

unsafe fn row_value(state: *const u8, row: u32, field: u64, no_row: u64) -> f32 {
    unsafe {
        let count = state.add(4).cast::<u32>().read_unaligned();
        let rows = state.add(8).cast::<u64>().read_unaligned();
        let at = if row < count {
            rows + u64::from(row) * ROW + field
        } else {
            no_row + field
        };
        (at as *const f32).read_unaligned()
    }
}

/// # Safety
/// Called by the title only, with its arguments.
pub(crate) unsafe extern "win64" fn value_now(state: *const u8, row: u32, flags: u32) -> f32 {
    let r = READERS
        .get()
        .expect("the readers are replaced only once known");
    let own = unsafe { row_value(state, row, ROW_NOW, r.no_row) };
    let value = ours_now(state as u64).map_or(own, |v| further(own, v));
    unsafe { (r.filter)(state, value, flags) }
}

/// # Safety
/// Called by the title only, with its arguments.
pub(crate) unsafe extern "win64" fn value_before(state: *const u8, row: u32, flags: u32) -> f32 {
    let r = READERS
        .get()
        .expect("the readers are replaced only once known");
    let own = unsafe { row_value(state, row, ROW_BEFORE, r.no_row) };
    let value = ours_before(state as u64).map_or(own, |v| further(own, v));
    unsafe { (r.filter)(state, value, flags) }
}

/// # Safety
/// `action` is null or an action of the title's.
pub(crate) unsafe fn pressed_at(action: *const u8, state_at: usize, flags_at: usize) -> bool {
    if action.is_null() {
        return false;
    }
    let (bits, enabled) = unsafe {
        let state = action.add(state_at);
        (
            action.add(flags_at).read(),
            state.add(0x45).read() == 1 && state.add(0x46).read() & 1 == 0,
        )
    };
    if !enabled {
        return false;
    }
    if bits & 2 != 0 && bits & 1 != 0 {
        return true;
    }
    ours_now(action as u64 + state_at as u64).is_some_and(|v| v.abs() > 0.5)
}

/// # Safety
/// Called by the title only, with its argument.
pub(crate) unsafe extern "win64" fn pressed(action: *const u8) -> bool {
    unsafe { pressed_at(action, STATE_AT.load(Relaxed), PRESSED_FLAGS_AT) }
}

pub(crate) const PRESSED_FLAGS_AT: usize = 0x158;
pub(crate) static STATE_AT: AtomicUsize = AtomicUsize::new(0);
