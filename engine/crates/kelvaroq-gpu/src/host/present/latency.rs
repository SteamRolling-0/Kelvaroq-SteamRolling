// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::tearing::{SwapChain, Timing};
use crate::presentation::{antilag, framegen::dlssfg, reflex};
use reflex::Driver;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Instant;
use windows::Win32::Foundation::{E_HANDLE, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Dxgi::{DXGI_FRAME_STATISTICS, IDXGISwapChain3};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::Result;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    One,
    Two,
    Auto,
}

static MODE: LazyLock<Mode> =
    LazyLock::new(|| Mode::parse(std::env::var("KELVAROQ_FRAME_LATENCY").ok().as_deref()));

impl SwapChain {
    pub(crate) fn measuring_latency() -> bool {
        static STATS: LazyLock<bool> =
            LazyLock::new(|| std::env::var("KELVAROQ_FRAME_LATENCY_STATS").as_deref() == Ok("1"));
        *MODE != Mode::Off || *STATS
    }
}

impl Mode {
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("1") => Self::One,
            Some("2") => Self::Two,
            Some("auto") => Self::Auto,
            _ => Self::Off,
        }
    }

    fn limit(self, proxy: bool, generating: bool, driver: Driver) -> Option<u32> {
        if proxy || generating || driver != Driver::None {
            return None;
        }
        match self {
            Self::Off => None,
            Self::One | Self::Auto => Some(1),
            Self::Two => Some(2),
        }
    }
}

fn layer_frames() -> bool {
    dlssfg::requested() || dlssfg::running().is_some()
}

fn driver() -> Driver {
    reflex::pacer(antilag::last_accepted() == Some(true))
}

pub(super) enum Binding {
    Disabled,
    Ordinary,
    Waitable(Arc<Waiter>),
}

impl Binding {
    pub(super) fn create(
        timing: Timing,
        proxy: bool,
        make: impl Fn(Timing) -> Result<IDXGISwapChain3>,
    ) -> Result<(SwapChain, Self)> {
        Self::create_for(timing, *MODE, proxy, layer_frames(), driver(), make)
    }

    fn create_for(
        timing: Timing,
        mode: Mode,
        proxy: bool,
        generating: bool,
        driver: Driver,
        make: impl Fn(Timing) -> Result<IDXGISwapChain3>,
    ) -> Result<(SwapChain, Self)> {
        let plain = |binding| {
            Ok((
                SwapChain {
                    raw: make(timing)?,
                    timing,
                },
                binding,
            ))
        };
        if mode == Mode::Off || proxy {
            return plain(Self::Disabled);
        }
        let Some(limit) = mode.limit(proxy, generating, driver) else {
            return plain(Self::Ordinary);
        };
        let timing = timing.waitable();
        let made = make(timing).and_then(|raw| {
            let waiter = Waiter::new(&raw, limit)?;
            Ok((SwapChain { raw, timing }, Self::Waitable(Arc::new(waiter))))
        });
        match made {
            Ok(chain) => {
                tracing::info!(limit, "DXGI frame latency before simulation");
                Ok(chain)
            }
            Err(error) => {
                tracing::warn!(%error, "DXGI frame latency unavailable, using an ordinary chain");
                plain(Self::Disabled)
            }
        }
    }

    pub(super) fn publish(&self) {
        if let Self::Waitable(waiter) = self {
            *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(waiter);
        }
    }

    pub(super) fn replace(&self) -> bool {
        !matches!(self, Self::Disabled) && self.changes(*MODE, layer_frames(), driver())
    }

    fn changes(&self, mode: Mode, generating: bool, driver: Driver) -> bool {
        let wanted = mode.limit(false, generating, driver).is_some();
        matches!(
            (self, wanted),
            (Self::Ordinary, true) | (Self::Waitable(_), false)
        )
    }
}

static CURRENT: Mutex<Weak<Waiter>> = Mutex::new(Weak::new());
const TIMEOUT_MS: u32 = 100;

pub(super) fn active() -> bool {
    CURRENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .strong_count()
        != 0
}

pub(super) struct Waiter {
    handle: OwnedHandle,
    polling: AtomicBool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Ready,
    Timeout,
    Skipped,
    Failed,
}

impl Waiter {
    fn new(raw: &IDXGISwapChain3, limit: u32) -> Result<Self> {
        unsafe {
            raw.SetMaximumFrameLatency(limit)?;
            let handle = raw.GetFrameLatencyWaitableObject();
            if handle.is_invalid() {
                return Err(E_HANDLE.into());
            }
            Ok(Self {
                handle: OwnedHandle::from_raw_handle(handle.0),
                polling: AtomicBool::new(false),
            })
        }
    }

    fn wait(&self) -> Outcome {
        let poll = self.polling.load(Relaxed);
        let timeout = if poll { 0 } else { TIMEOUT_MS };
        let handle = HANDLE(self.handle.as_raw_handle());
        let result = unsafe { WaitForSingleObject(handle, timeout) };
        self.polling.store(result != WAIT_OBJECT_0, Relaxed);
        match result {
            WAIT_OBJECT_0 => Outcome::Ready,
            WAIT_TIMEOUT if poll => Outcome::Skipped,
            WAIT_TIMEOUT => Outcome::Timeout,
            _ => Outcome::Failed,
        }
    }
}

impl SwapChain {
    pub(crate) fn pace_tick(driver: Driver) {
        if *MODE == Mode::Off || MODE.limit(false, layer_frames(), driver).is_none() {
            return;
        }
        let waiter = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
        let Some(waiter) = waiter else { return };
        let start = Instant::now();
        let outcome = waiter.wait();
        let us = start.elapsed().as_micros() as u64;
        let mut ahead = super::presents_ahead();
        let stats = &mut ahead.get_or_insert_with(Default::default).latency;
        stats.record_wait(us, outcome);
    }
}

#[derive(Default)]
pub(super) struct Samples {
    pub(super) count: u64,
    pub(super) max: u64,
    total: u64,
}

impl Samples {
    pub(super) fn record(&mut self, value: u64) {
        self.count += 1;
        self.max = self.max.max(value);
        self.total += value;
    }

    pub(super) fn mean(&self) -> f64 {
        self.total as f64 / self.count.max(1) as f64
    }
}

#[derive(Default)]
pub(super) struct Stats {
    wait: Samples,
    queued: Samples,
    simulation: Samples,
    timeouts: u64,
    failed: u64,
    skipped: u64,
}

impl Stats {
    fn record_wait(&mut self, us: u64, outcome: Outcome) {
        self.wait.record(us);
        self.timeouts += u64::from(outcome == Outcome::Timeout);
        self.failed += u64::from(outcome == Outcome::Failed);
        self.skipped += u64::from(outcome == Outcome::Skipped);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.wait.count == 0 && self.queued.count == 0 && self.simulation.count == 0
    }
}

impl std::fmt::Display for Stats {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !SwapChain::measuring_latency() {
            return Ok(());
        }
        write!(
            out,
            ", DXGI queued avg={:.2} max={} samples={}, wait_us avg={:.1} max={} ticks={} timeouts={} polls_skipped={} failed={}, \
             simulation_to_present_us avg={:.1} max={} samples={}",
            self.queued.mean(),
            self.queued.max,
            self.queued.count,
            self.wait.mean(),
            self.wait.max,
            self.wait.count,
            self.timeouts,
            self.skipped,
            self.failed,
            self.simulation.mean(),
            self.simulation.max,
            self.simulation.count,
        )
    }
}

impl SwapChain {
    pub(crate) fn simulation_presented(us: u64) {
        if Self::measuring_latency() {
            let mut ahead = super::presents_ahead();
            ahead
                .get_or_insert_with(Default::default)
                .latency
                .simulation
                .record(us);
        }
    }
}

pub(super) fn presented(chain: &IDXGISwapChain3) {
    if !SwapChain::measuring_latency() {
        return;
    }
    if let Some(depth) = queue_depth(chain) {
        let mut ahead = super::presents_ahead();
        ahead
            .get_or_insert_with(Default::default)
            .latency
            .queued
            .record(u64::from(depth));
    }
}

fn queue_depth(chain: &IDXGISwapChain3) -> Option<u32> {
    let mut stats = DXGI_FRAME_STATISTICS::default();
    unsafe {
        let sent = chain.GetLastPresentCount().ok()?;
        chain.GetFrameStatistics(&mut stats).ok()?;
        if stats.PresentCount == 0 {
            return None;
        }
        sent.checked_sub(stats.PresentCount)
    }
}
