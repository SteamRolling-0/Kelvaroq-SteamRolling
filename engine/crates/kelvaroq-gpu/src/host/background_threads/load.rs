// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) fn enabled(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(super) struct Times {
    created: u64,
    kernel: u64,
    user: u64,
}

impl Times {
    fn delta(&self, before: &Self) -> Option<u64> {
        if self.created == 0 || self.created != before.created {
            return None;
        }
        self.kernel
            .checked_sub(before.kernel)?
            .checked_add(self.user.checked_sub(before.user)?)
    }
}

struct Load {
    ticks: u64,
    threads: usize,
    window: Duration,
}

#[derive(Default)]
pub(super) struct Sampler {
    at: Option<Instant>,
    previous: HashMap<u32, Times>,
}

impl Sampler {
    pub(super) fn report(&mut self, threads: &[u32], read: impl FnMut(u32) -> Option<Times>) {
        if let Some(load) = self.sample(Instant::now(), threads, read) {
            tracing::info!(
                target: "kelvaroq_gpu::host",
                "driver background load: cpu_ms={:.4} threads={} window_ms={:.3}",
                load.ticks as f64 / 10_000.0,
                load.threads,
                load.window.as_secs_f64() * 1_000.0
            );
        }
    }

    fn sample(
        &mut self,
        now: Instant,
        threads: &[u32],
        mut read: impl FnMut(u32) -> Option<Times>,
    ) -> Option<Load> {
        if self
            .at
            .is_some_and(|at| now.saturating_duration_since(at) < super::PERIOD)
        {
            return None;
        }
        let current = threads
            .iter()
            .filter_map(|&id| read(id).map(|times| (id, times)))
            .collect();
        let before = std::mem::replace(&mut self.previous, current);
        let window = now.duration_since(self.at.replace(now)?);
        let mut load = Load {
            ticks: 0,
            threads: 0,
            window,
        };
        for (id, times) in &self.previous {
            if let Some(delta) = before.get(id).and_then(|old| times.delta(old)) {
                load.ticks = load.ticks.checked_add(delta)?;
                load.threads += 1;
            }
        }
        (load.threads > 0).then_some(load)
    }
}

fn background_time(name: &str, query: impl FnOnce() -> Option<Times>) -> Option<Times> {
    if super::is_background(name) {
        query()
    } else {
        None
    }
}

pub(super) fn read(id: u32) -> Option<Times> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetProcessIdOfThread, GetThreadTimes, OpenThread,
        THREAD_QUERY_LIMITED_INFORMATION,
    };

    let raw = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id) };
    if raw.is_null() {
        return None;
    }
    let thread = unsafe { OwnedHandle::from_raw_handle(raw) };
    let handle = thread.as_raw_handle();
    if unsafe { GetProcessIdOfThread(handle) != GetCurrentProcessId() } {
        return None;
    }
    let name = unsafe { super::name(handle) };
    background_time(&name, || {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ok =
            unsafe { GetThreadTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
        let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        (ok != 0).then(|| Times {
            created: ticks(created),
            kernel: ticks(kernel),
            user: ticks(user),
        })
    })
}
