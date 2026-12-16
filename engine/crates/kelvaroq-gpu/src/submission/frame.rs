// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::device::object::{HRESULT, S_FALSE, S_OK, This};

mod deadline;
mod displayed;
pub use displayed::enabled as displayed_cap_enabled;
pub use displayed::{
    choice_offered as cap_frames_offered, forced as cap_frames_forced, pictures_now,
    set_setting as set_cap_frames, setting as cap_frames_setting,
};
pub(crate) use displayed::displayed_cap;

const WAIT_EXPIRED: HRESULT = S_FALSE;
const EVENT_ORIGIN: u32 = 0;
const WAIT_FLAG_TOKEN_ON_TIMEOUT: u32 = 2;
const BASE_INTERVAL: Duration = Duration::from_micros(16_667);

struct Pacer {
    start: Instant,
    guest_interval: Duration,
    cap: Option<Duration>,
    displayed: Option<displayed::Limit>,
    asked: Option<displayed::Asked>,
    first: u64,
    live: Option<live::Live>,
}

impl Pacer {
    fn interval(&self) -> Duration {
        test_interval().or(self.cap).unwrap_or(self.guest_interval)
    }

    fn rebase_ticks(&mut self) {
        self.start = Instant::now();
        self.first = LAST_TICK.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0);
    }
}

fn test_interval() -> Option<Duration> {
    static TEST: LazyLock<Option<Duration>> = LazyLock::new(|| {
        let hz = std::env::var("KELVAROQ_FRAME_HZ").ok()?.trim().parse::<u32>().ok().filter(|hz| (5..=120).contains(hz))?;
        tracing::info!(hz, "frame interval: the clock held at a test rate (KELVAROQ_FRAME_HZ)");
        Some(Duration::from_micros(1_000_000 / u64::from(hz)))
    });
    *TEST
}

static PACER: LazyLock<Mutex<Pacer>> = LazyLock::new(|| {
    Mutex::new(Pacer {
        start: Instant::now(),
        guest_interval: BASE_INTERVAL,
        cap: None,
        displayed: None,
        asked: None,
        first: 0,
        live: None,
    })
});
static FRAMES_BEGUN: AtomicU64 = AtomicU64::new(0);

fn lock_pacer() -> std::sync::MutexGuard<'static, Pacer> {
    PACER.lock().unwrap_or_else(|e| e.into_inner())
}

mod live;

pub fn live_rate(fps: Option<u32>) {
    if !live::on() {
        return;
    }
    let mut c = lock_pacer();
    let Some(interval) = fps.and_then(live::interval_of) else {
        c.live = None;
        return;
    };
    c.live = Some(live::Live { interval, until: current() + live::WINDOW_FRAMES });
    if c.guest_interval != interval {
        tracing::info!(?interval, before = ?c.guest_interval, "frame interval: given by the settings menu, run at once");
        c.guest_interval = interval;
        c.rebase_ticks();
    }
}

fn hold_40() -> bool {
    static HOLD: LazyLock<bool> = LazyLock::new(|| {
        std::env::var("KELVAROQ_CAP_40")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    });
    *HOLD
}

fn counts_displayed() -> bool {
    displayed_cap_enabled() && test_interval().is_none()
}

pub fn set_rate(rate: Option<f64>, forced: bool) {
    lock_pacer().select_rate(rate, forced, hold_40(), counts_displayed());
}

fn reselect() {
    let enabled = counts_displayed();
    lock_pacer().reselect(enabled);
}

fn clock_cap(rate: Option<f64>, forced: bool, hold: bool) -> Option<Duration> {
    match rate {
        Some(20.0) => Some(Duration::from_millis(50)),
        Some(40.0) if hold => Some(Duration::from_millis(25)),
        Some(120.0) => Some(Duration::from_nanos(1_000_000_000 / 120)),
        Some(1000.0) if !forced => Some(Duration::ZERO),
        _ => None,
    }
}

pub fn set_cap(cap: Option<Duration>) {
    let mut c = lock_pacer();
    c.displayed = None;
    c.asked = None;
    c.change_cap(cap);
}

pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let asked = match length {
        0 => BASE_INTERVAL,
        us => Duration::from_micros(u64::from(us)),
    };
    let mut c = lock_pacer();
    let (interval, open) = live::answered(asked, c.live, current());
    if !open {
        c.live = None;
    }
    if let Some(cap) = c.cap.filter(|&cap| !cap.is_zero() && cap != asked) {
        tracing::info!(?asked, ?cap, "frame interval: keeping the selected clock");
    } else if interval == asked {
        tracing::info!(?interval, "frame interval: asked by the title");
    } else {
        tracing::info!(?asked, ?interval, "frame interval: asked by the title as its settings change, the new rate kept");
    }
    c.guest_interval = interval;
    c.rebase_ticks();
    S_OK
}

fn effective_interval() -> Duration {
    lock_pacer().interval()
}

pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

pub fn current() -> u64 {
    FRAMES_BEGUN.load(Ordering::Relaxed)
}

static LAST_TICK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn slot_of(kind: u32) -> &'static AtomicU64 {
    &LAST_TICK[(kind as usize).min(LAST_TICK.len() - 1)]
}

fn due_tick(kind: u32) -> (u64, Duration) {
    let mut c = lock_pacer();
    c.refresh_generation();
    let interval = c.interval();
    if interval.is_zero() {
        return (slot_of(kind).load(Ordering::Relaxed) + 1, Duration::ZERO);
    }
    let elapsed = c.start.elapsed().as_nanos();
    let interval = interval.as_nanos();
    let tick =
        (c.first + (elapsed / interval + 1) as u64).max(slot_of(kind).load(Ordering::Relaxed) + 1);
    let at = u128::from(tick - c.first) * interval;
    (
        tick,
        Duration::from_nanos(at.saturating_sub(elapsed) as u64),
    )
}

pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    kelvaroq_tracy::title_thread_name("title: waits for frame events");
    let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::FrameWait);
    let origin = kind == EVENT_ORIGIN;
    let (mut tick, mut wait) = due_tick(kind);
    let target = Instant::now() + wait;
    let limit = Duration::from_millis(u64::from(timeout_ms));
    let _timed = crate::diag::frame_waits::time_guest_call(if limit < effective_interval() {
        crate::diag::frame_waits::GuestCall::EventPoll
    } else {
        crate::diag::frame_waits::GuestCall::EventWait
    });
    if limit >= wait
        && tick > slot_of(kind).load(Ordering::Relaxed) + 1
    {
        tick -= 1;
        wait = Duration::ZERO;
    }
    crate::diag::frame_waits::slept(wait.min(limit).as_micros() as u64);
    let hr = if wait > limit {
        std::thread::sleep(limit);
        WAIT_EXPIRED
    } else {
        deadline::wait_until(target, wait);
        slot_of(kind).fetch_max(tick, Ordering::Relaxed);
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        use crate::diag::copy_counts::{C, add};
        add(C::PaceWaits, 1);
        add(C::PaceUs, wait.min(limit).as_micros() as u64);
    }
    if origin && (hr == S_OK || flags & WAIT_FLAG_TOKEN_ON_TIMEOUT != 0) {
        let frame = FRAMES_BEGUN.fetch_add(1, Ordering::Relaxed) + 1;
        super::draw::record_census::boundary(frame - 1);
        kelvaroq_tracy::frame_mark_named!("title frame (origin event)");
        crate::host::tick();
        crate::diag::stall::start();
        crate::presentation::reflex::submit_begin();
        if !token.is_null() {
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::trace!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait: returned"
    );
    hr
}

pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        unsafe { count.write(0) };
    }
    S_OK
}
