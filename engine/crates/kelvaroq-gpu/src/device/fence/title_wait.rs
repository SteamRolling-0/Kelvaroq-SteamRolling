// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED
        .get_or_init(|| std::env::var("KELVAROQ_FENCE_WAIT_ADDRESS").is_ok_and(|s| s.trim() == "1"))
}

#[derive(Default)]
pub(super) struct Access {
    generation: AtomicU32,
    exposed: AtomicBool,
    export: OnceLock<()>,
    readers: RwLock<()>,
}

impl Access {
    pub(super) fn moved(&self) {
        self.generation.fetch_add(1, Ordering::Release);
        unsafe {
            windows_sys::Win32::System::Threading::WakeByAddressAll(self.generation.as_ptr().cast())
        }
    }

    pub(super) fn expose(&self) {
        self.export.get_or_init(|| {
            self.exposed.store(true, Ordering::Release);
            self.moved();
            drop(self.readers.write().unwrap_or_else(|e| e.into_inner()));
        });
    }

    fn sleep(&self, generation: u32, ms: u32) -> bool {
        unsafe {
            windows_sys::Win32::System::Threading::WaitOnAddress(
                self.generation.as_ptr().cast(),
                (&raw const generation).cast(),
                size_of::<u32>(),
                ms,
            ) != 0
        }
    }
}

#[derive(Clone, Copy)]
struct Limits {
    sleep_ms: u32,
    hand_over: Duration,
}

const TITLE: Limits = Limits {
    sleep_ms: 4,
    hand_over: Duration::from_secs(1),
};
const SLOTS: usize = 8;
const LOST: u64 = u64::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    BeforeFirstRead,
    BeforeSleep,
    Timeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    AtOnce,
    AfterPauses,
    Woken,
    Unannounced,
    Lost,
    HandedBack,
    Crowded,
    Refused,
}

fn reached(value: u64, target: u64) -> bool {
    value.wrapping_sub(target) & (1 << 55) == 0
}

struct Sleepers {
    count: AtomicUsize,
    off: AtomicBool,
}

impl Sleepers {
    const fn new() -> Self {
        Self {
            count: AtomicUsize::new(0),
            off: AtomicBool::new(false),
        }
    }

    fn wait(
        &self,
        counter: &AtomicU64,
        access: &Access,
        target: u64,
        limits: Limits,
        mut boundary: impl FnMut(Boundary),
    ) -> Ended {
        let refused = || access.exposed.load(Ordering::Acquire) || self.off.load(Ordering::Acquire);
        if refused() {
            return Ended::Refused;
        }
        let _reader = access.readers.read().unwrap_or_else(|e| e.into_inner());
        if refused() {
            return Ended::Refused;
        }
        boundary(Boundary::BeforeFirstRead);
        for pause in 0..=64 {
            let value = counter.load(Ordering::Acquire);
            if value == LOST {
                return Ended::Lost;
            }
            if reached(value, target) {
                return if pause == 0 {
                    Ended::AtOnce
                } else {
                    Ended::AfterPauses
                };
            }
            std::hint::spin_loop();
        }
        if self
            .count
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < SLOTS).then_some(n + 1)
            })
            .is_err()
        {
            return Ended::Crowded;
        }
        let start = Instant::now();
        let ended = loop {
            let generation = access.generation.load(Ordering::Acquire);
            if refused() {
                break Ended::Refused;
            }
            let before = counter.load(Ordering::Acquire);
            if before == LOST {
                break Ended::Lost;
            }
            if reached(before, target) {
                break Ended::Woken;
            }
            if start.elapsed() >= limits.hand_over {
                break Ended::HandedBack;
            }
            boundary(Boundary::BeforeSleep);
            if !access.sleep(generation, limits.sleep_ms) {
                boundary(Boundary::Timeout);
            }
            if counter.load(Ordering::Acquire) != before
                && access.generation.load(Ordering::Acquire) == generation
            {
                self.off.store(true, Ordering::Release);
                break Ended::Unannounced;
            }
        };
        self.count.fetch_sub(1, Ordering::Relaxed);
        ended
    }
}

static SLEEPERS: Sleepers = Sleepers::new();

thread_local! {
    static POLL_READ: Cell<*const c_void> = const { Cell::new(std::ptr::null()) };
}

pub(super) fn take_poll_read(object: *const c_void) -> bool {
    POLL_READ.with(|slot| {
        if slot.get() != object {
            return false;
        }
        slot.set(std::ptr::null());
        true
    })
}

/// # Safety
/// A non-null `object` must be a live COM interface. `poll` must call the verified default
/// guest wait directly. Its first address lookup borrows the counter only to read it.
pub unsafe fn wait_then_poll<R>(object: *const c_void, target: u64, poll: impl FnOnce() -> R) -> R {
    let end = unsafe { serve_with(object, target, TITLE, |_| {}) };
    if end == Ended::Unannounced {
        tracing::warn!("fence: unannounced counter change, returning to guest waits");
    }
    let read = if matches!(end, Ended::AtOnce | Ended::AfterPauses | Ended::Woken) {
        object
    } else {
        std::ptr::null()
    };
    POLL_READ.with(|slot| {
        struct Restore<'a>(&'a Cell<*const c_void>, *const c_void);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let _restore = Restore(slot, slot.replace(read));
        poll()
    })
}

unsafe fn serve_with(
    object: *const c_void,
    target: u64,
    limits: Limits,
    boundary: impl FnMut(Boundary),
) -> Ended {
    if object.is_null() || !unsafe { super::is_own(object.cast()) } {
        return Ended::Refused;
    }
    let fence = super::fence(object.cast());
    let Some(access) = &fence.address_wait else {
        return Ended::Refused;
    };
    SLEEPERS.wait(&fence.value, access, target, limits, boundary)
}
