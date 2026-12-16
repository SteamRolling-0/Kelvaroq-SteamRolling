// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::AtomicBool;
use std::sync::{MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use super::flights::{
    BATCH_RETIRED, Flight, LINE, LINE_MOVED, Late, Line, RELAY_MOVED, say_flights,
};
use super::removal::{last_notes, thread_id};
use super::*;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FENCE_LOST").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "a lost card at a fence read: the sends stop, the waits end, one report \
             (KELVAROQ_FENCE_LOST=0: a fence at u64::MAX counts as reached, as before)"
        );
        on
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Reach {
    Reached,
    Running,
    Lost,
}

static LOST: AtomicBool = AtomicBool::new(false);

static FIRST: OnceLock<(u32, String)> = OnceLock::new();

static REPORTER: AtomicU32 = AtomicU32::new(0);

static MET: AtomicU32 = AtomicU32::new(0);

pub(super) fn lost() -> bool {
    LOST.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn reach(device: &ID3D12Device, fence: &ID3D12Fence, value: u64) -> Reach {
    standing(completed(device, fence), value)
}

fn standing(done: Option<u64>, value: u64) -> Reach {
    match done {
        None => Reach::Lost,
        Some(done) if done >= value => Reach::Reached,
        Some(_) => Reach::Running,
    }
}

pub(super) fn completed(device: &ID3D12Device, fence: &ID3D12Fence) -> Option<u64> {
    let done = unsafe { fence.GetCompletedValue() };
    (done != u64::MAX || !removed(device)).then_some(done)
}

#[cold]
fn removed(device: &ID3D12Device) -> bool {
    if !on() {
        return false;
    }
    if lost() {
        return true;
    }
    match unsafe { device.GetDeviceRemovedReason() } {
        Ok(()) => false,
        Err(e) => {
            lost_at(e.code().0 as u32, e.message().trim());
            true
        }
    }
}

pub(super) fn lost_at(code: u32, message: &str) {
    if !on() || FIRST.set((code, message.to_owned())).is_err() {
        return;
    }
    claim_report();
    LOST.store(true, Ordering::Release);
    let spawned = std::thread::Builder::new()
        .name("kelvaroq-card-lost".into())
        .spawn(after_loss);
    if let Err(e) = spawned {
        tracing::error!(
            target: "kelvaroq_gpu::host",
            error = %e,
            "the card lost: no thread of its own, the waits woken from here and nothing let go"
        );
        notify();
    }
}

pub(super) fn first_reason() -> Option<(u32, String)> {
    FIRST.get().cloned()
}

fn after_loss() {
    drop(line_within(Duration::from_millis(100)));
    notify();
    super::objects::bury(u64::MAX);
}

fn notify() {
    BATCH_RETIRED.notify_all();
    LINE_MOVED.notify_all();
    RELAY_MOVED.notify_all();
}

fn line_within(most: Duration) -> Option<MutexGuard<'static, Line>> {
    let until = Instant::now() + most;
    loop {
        match LINE.try_lock() {
            Ok(line) => return Some(line),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(TryLockError::WouldBlock) => return None,
        }
    }
}

fn claim_report() -> bool {
    if !on() {
        return true;
    }
    let me = thread_id();
    match REPORTER.compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => true,
        Err(owner) => owner == me,
    }
}

fn wait_for_end() -> ! {
    loop {
        std::thread::park();
    }
}

#[inline]
pub(super) fn send_gate(what: &str) {
    if lost() {
        stop(what);
    }
}

#[cold]
pub(super) fn stop(what: &str) -> ! {
    MET.fetch_add(1, Ordering::Relaxed);
    if !claim_report() {
        wait_for_end();
    }
    report(what)
}

pub(super) fn reporting(device: &ID3D12Device) {
    if !lost()
        && let Err(e) = unsafe { device.GetDeviceRemovedReason() }
    {
        lost_at(e.code().0 as u32, e.message().trim());
    }
    if !claim_report() {
        wait_for_end();
    }
}

fn report(what: &str) -> ! {
    let Some(host) = made() else {
        fail(format_args!(
            "host GPU device removed, found at a fence read ({what})"
        ));
    };
    let items = match line_within(Duration::from_millis(50)) {
        Some(mut line) => std::mem::take(&mut line.line),
        None => {
            tracing::error!(
                target: "kelvaroq_gpu::host",
                "device removal: the line of flights was held by another thread; its flights are not said"
            );
            Vec::new()
        }
    };
    let flights: Vec<&Flight> = items
        .iter()
        .filter_map(|item| match item {
            Late::Run(flight) => Some(flight),
            _ => None,
        })
        .collect();
    let runs: Vec<&HostList> = flights
        .iter()
        .flat_map(|f| f.order.iter().map(|&i| f.lists[i].host()))
        .collect();
    if !flights.is_empty() {
        say_flights(&flights, "in the line at the loss", 3, true);
    }
    fail(format_args!(
        "host GPU device removed, found at a fence read ({what}); {} submissions in flight of {} \
         lists{}{}; threads of ours stopped at it: {}",
        flights.len(),
        runs.len(),
        host.removal_data(&runs, super::mesh_trail::Scope::Flights(&flights)),
        last_notes(&runs),
        MET.load(Ordering::Relaxed)
    ))
}

impl Host {
    pub(super) fn reach(&self, fence: &ID3D12Fence, value: u64) -> Reach {
        let done = completed(&self.device, fence);
        if let Some(done) = done {
            super::queue_trail::seen(self, fence, done);
        }
        standing(done, value)
    }

    pub(super) fn completed(&self, fence: &ID3D12Fence) -> Option<u64> {
        completed(&self.device, fence)
    }
}
