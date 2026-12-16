// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::Duration;

use super::objects::DROP_COUNTS;
use super::submit::{FINISHED, STARTED};

const EVERY: Duration = Duration::from_secs(15);

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled(std::env::var("KELVAROQ_REMOVAL_WATCH").ok().as_deref()))
}

fn enabled(asked: Option<&str>) -> bool {
    asked.is_some_and(|value| value.trim() == "1")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    at_ms: u64,
    private_mb: u64,
    working_set_mb: u64,
    card_used_mib: u64,
    card_budget_mib: u64,
    views_alive: u64,
    view_entries: u64,
    view_table_mb: u64,
    ownerless: u64,
    shapes: u64,
    immediate_drops: u64,
    deferred_drops: u64,
    submissions_started: u64,
    submissions_finished: u64,
}

static LAST: Mutex<Option<(Reading, String)>> = Mutex::new(None);

pub(super) fn start() {
    if !on() {
        return;
    }
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "removal watch: resource trends every 15 s (KELVAROQ_REMOVAL_WATCH=1; off by default)"
        );
        if let Err(error) = std::thread::Builder::new().name("kelvaroq-removal-watch".into()).spawn(|| {
            loop {
                sample();
                std::thread::sleep(EVERY);
            }
        }) {
            tracing::warn!(
                target: "kelvaroq_gpu::host",
                %error,
                "removal watch: the sampling thread could not start"
            );
        }
    });
}

fn process_memory() -> [u64; 2] {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    [counters.PagefileUsage as u64, counters.WorkingSetSize as u64]
}

fn reading() -> Reading {
    let [private, working_set] = process_memory();
    let card = super::made().and_then(super::Host::video_memory).unwrap_or_default();
    let views = crate::submission::descriptor::view_census();
    Reading {
        at_ms: super::now_ms(),
        private_mb: private >> 20,
        working_set_mb: working_set >> 20,
        card_used_mib: card[1] >> 20,
        card_budget_mib: card[0] >> 20,
        views_alive: views.entries.saturating_sub(views.free),
        view_entries: views.entries,
        view_table_mb: views.table_bytes >> 20,
        ownerless: views.ownerless,
        shapes: views.shapes,
        immediate_drops: DROP_COUNTS[0].load(Relaxed),
        deferred_drops: DROP_COUNTS[1].load(Relaxed),
        submissions_started: STARTED.load(Relaxed),
        submissions_finished: FINISHED.load(Relaxed),
    }
}

fn per_minute(after: u64, before: u64, elapsed_ms: u64) -> f64 {
    (after as f64 - before as f64) * 60_000.0 / elapsed_ms.max(1) as f64
}

fn line(current: &Reading, previous: Option<&Reading>) -> String {
    let mut text = format!(
        "removal watch: at {:.1} s, private {} MB, working set {} MB, card {}/{} MiB; views {} alive \
         of {} entries, table {} MB, ownerless {}, shapes {}; drops {} immediate, {} deferred; \
         submissions {} started, {} finished",
        current.at_ms as f64 / 1000.0,
        current.private_mb,
        current.working_set_mb,
        current.card_used_mib,
        current.card_budget_mib,
        current.views_alive,
        current.view_entries,
        current.view_table_mb,
        current.ownerless,
        current.shapes,
        current.immediate_drops,
        current.deferred_drops,
        current.submissions_started,
        current.submissions_finished,
    );
    if let Some(before) = previous {
        let elapsed = current.at_ms.saturating_sub(before.at_ms);
        text.push_str(&format!(
            "; per minute: private {:+.1} MB, views {:+.1}, table {:+.2} MB, ownerless {:+.1}, \
             deferred drops {:+.1}, unfinished submissions {:+.1}",
            per_minute(current.private_mb, before.private_mb, elapsed),
            per_minute(current.views_alive, before.views_alive, elapsed),
            per_minute(current.view_table_mb, before.view_table_mb, elapsed),
            per_minute(current.ownerless, before.ownerless, elapsed),
            per_minute(current.deferred_drops, before.deferred_drops, elapsed),
            per_minute(
                current.submissions_started.saturating_sub(current.submissions_finished),
                before.submissions_started.saturating_sub(before.submissions_finished),
                elapsed,
            ),
        ));
    }
    text
}

fn sample() -> String {
    let current = reading();
    let mut last = LAST.lock().unwrap_or_else(|error| error.into_inner());
    let text = line(&current, last.as_ref().map(|(before, _)| before));
    tracing::info!(target: "kelvaroq_gpu::host", "{text}");
    *last = Some((current, text.clone()));
    text
}

pub(super) fn at_removal() {
    if !on() {
        return;
    }
    let latest = match LAST.try_lock() {
        Ok(last) => last.as_ref().map(|(_, text)| text.clone()),
        Err(TryLockError::Poisoned(error)) => error.into_inner().as_ref().map(|(_, text)| text.clone()),
        Err(TryLockError::WouldBlock) => None,
    };
    match latest {
        Some(text) => tracing::error!(
            target: "kelvaroq_gpu::host",
            "device removal: latest resource trend before the loss: {text}"
        ),
        None => tracing::error!(
            target: "kelvaroq_gpu::host",
            "device removal: no resource-trend sample available"
        ),
    }
}

#[cfg(test)]
pub(super) fn sample_for_test() -> String {
    sample()
}
