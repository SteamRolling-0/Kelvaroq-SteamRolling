// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(super) struct Pressure {
    next: f64,
    lows: u8,
}

impl Pressure {
    pub(super) fn new() -> Self {
        let on = std::env::var_os("KELVAROQ_CACHE_PAGE_PROBE").is_none_or(|v| v != "0");
        Self {
            next: if on { 2.0 } else { f64::INFINITY },
            lows: 0,
        }
    }

    pub(super) fn due(&mut self, now: f64, available: impl FnOnce() -> Option<u64>) -> bool {
        if now < self.next || now >= 15.0 {
            return false;
        }
        self.next = now + 0.5;
        if available().is_none_or(|bytes| bytes >= 2 << 30) {
            self.lows = 0;
            return false;
        }
        self.lows += 1;
        if self.lows < 3 {
            return false;
        }
        self.next = f64::INFINITY;
        true
    }
}

pub(super) fn pipeline_file(path: &str) -> bool {
    path.rsplit_once(r"\nvidia\dxcache\")
        .is_some_and(|(_, name)| {
            !name.contains('\\')
                && name.strip_suffix(".nvph").is_some_and(|stem| {
                    stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_hexdigit())
                })
        })
}

const CAP: usize = 4096;
const STRIDE: usize = 2 << 20;

#[derive(Default)]
pub(super) struct Pages(Vec<[usize; 2]>);

impl Pages {
    pub(super) fn add(&mut self, base: usize, len: usize) {
        let Some(end) = base.checked_add(len) else {
            return;
        };
        let left = CAP - self.0.len();
        self.0
            .extend((base..end).step_by(STRIDE).take(left).map(|p| [p, 0]));
    }

    pub(super) fn report(mut self, seconds: f64) {
        use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        if self.0.is_empty() {
            return;
        }
        let bytes = std::mem::size_of_val(self.0.as_slice()) as u32;
        let ok =
            unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), self.0.as_mut_ptr().cast(), bytes) };
        if ok != 0 {
            let outside = self.0.iter().filter(|p| p[1] & 1 == 0).count();
            tracing::info!(
                seconds,
                sampled = self.0.len(),
                outside,
                "driver cache pages outside the working set under memory pressure"
            );
        }
    }
}
