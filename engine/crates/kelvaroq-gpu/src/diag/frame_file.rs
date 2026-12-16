// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod busy;

use std::cell::Cell;
use std::sync::{LazyLock, Mutex};

use kelvaroq_tracy::frame_file;

pub use kelvaroq_tracy::frame_file::crash_report;

pub fn start() -> bool {
    super::hitch_window::start();
    super::load_stall::start();
    frame_file::start(crate::overlay::bench::presented, super::session::frame_path)
}

pub fn flush() {
    super::load_stall::report(true);
    frame_file::flush();
}

#[inline]
pub(crate) fn presenting(swap_chain: usize, generated: bool) {
    if !super::session::recording() {
        return;
    }
    let line = frame_file::presenting(swap_chain, generated, crate::overlay::bench::presented, super::session::frame_path);
    if let Some(line) = line
        && *BUSY_ON
    {
        let mut held = lock_busy();
        held.pairing.line(line);
        give_out(&mut held.pairing);
    }
}

static BUSY_ON: LazyLock<bool> = LazyLock::new(|| {
    let on = std::env::var_os("KELVAROQ_FRAME_BUSY").is_none_or(|v| v != "0");
    if !on {
        tracing::info!(
            target: "kelvaroq_gpu::diag::frame_file",
            "frame file: the card's and the engine's times at work left out (KELVAROQ_FRAME_BUSY=0)"
        );
    }
    on
});

#[inline]
fn taking() -> bool {
    frame_file::is_open() && *BUSY_ON
}

struct Busy {
    pairing: busy::Pairing,
    last: Option<busy::ThreadReading>,
}

static BUSY: Mutex<Busy> = Mutex::new(Busy { pairing: busy::Pairing::new(), last: None });

fn lock_busy() -> std::sync::MutexGuard<'static, Busy> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

fn give_out(pairing: &mut busy::Pairing) {
    pairing.take(|f| frame_file::frame_busy(f.line, f.gpu_us, f.cpu_us, f.wait));
}

pub(crate) fn frame_ended(timed: Option<u64>, shown_later: bool) {
    if !taking() {
        return;
    }
    let now = thread_reading();
    let recording = super::session::recording();
    let mut held = lock_busy();
    let state = &mut *held;
    let before = std::mem::replace(&mut state.last, now);
    let cpu_us = before.zip(now).and_then(|(before, now)| busy::cpu_us(&before, &now));
    state.pairing.reserve();
    state.pairing.ended(timed, cpu_us, recording, shown_later);
    give_out(&mut state.pairing);
}

pub(crate) fn card_time(timed: u64, busy_ms: Option<f64>, wait: Option<(u32, u32)>) {
    if !taking() {
        return;
    }
    let gpu_us = busy_ms.map(|ms| (ms * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32);
    let mut held = lock_busy();
    held.pairing.card(timed, gpu_us, wait);
    give_out(&mut held.pairing);
}

thread_local! {
    static SPUN: Cell<u64> = const { Cell::new(0) };
}

#[inline]
pub(crate) fn spin_starts() -> Option<u64> {
    taking().then(tsc)
}

#[inline]
pub(crate) fn spin_ended(started: Option<u64>) {
    if let Some(started) = started {
        SPUN.with(|spun| spun.set(spun.get() + tsc().saturating_sub(started)));
    }
}

#[inline]
fn tsc() -> u64 {
    #[allow(unused_unsafe)]
    unsafe {
        core::arch::x86_64::_rdtsc()
    }
}

#[cfg(test)]
pub(crate) fn thread_cycles() -> u64 {
    thread_reading().expect("thread cycle count").cycles
}

fn thread_reading() -> Option<busy::ThreadReading> {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: windows_sys::Win32::Foundation::HANDLE, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0u64;
    if unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) } == 0 {
        return None;
    }
    let tsc = tsc();
    let thread = unsafe { GetCurrentThreadId() };
    Some(busy::ThreadReading { thread, cycles, tsc, at: std::time::Instant::now(), spun: SPUN.with(Cell::get) })
}

#[cfg(test)]
pub(crate) fn cpu_timer() -> impl FnOnce() -> u32 {
    let start = thread_reading().expect("thread cycles");
    move || {
        let end = thread_reading().expect("thread cycles");
        busy::cpu_us(&start, &end).expect("consistent clocks on the same thread")
    }
}
