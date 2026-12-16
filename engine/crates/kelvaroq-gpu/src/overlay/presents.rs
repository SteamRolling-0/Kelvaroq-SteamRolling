// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod window;

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

struct Tally {
    calls: AtomicU64,
    taken: AtomicU64,
    shown: AtomicU64,
    frames: AtomicU64,
    provider: AtomicU64,
}

impl Tally {
    const fn new() -> Tally {
        Tally {
            calls: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            shown: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            provider: AtomicU64::new(0),
        }
    }

    fn presented(&self, result: i32) -> bool {
        self.calls.fetch_add(1, Relaxed);
        let taken = result == 0;
        if taken {
            self.taken.fetch_add(1, Relaxed);
            self.shown.fetch_add(1, Relaxed);
        }
        taken
    }

    fn counts(&self) -> [u64; 5] {
        [
            &self.calls,
            &self.taken,
            &self.shown,
            &self.frames,
            &self.provider,
        ]
        .map(|c| c.load(Relaxed))
    }
}

static TALLY: Tally = Tally::new();

pub(crate) fn presented(result: windows::core::HRESULT) -> bool {
    TALLY.presented(result.0)
}

pub(crate) fn generated(n: u32) {
    TALLY.shown.fetch_add(u64::from(n), Relaxed);
    crate::diag::dark_entry::provider_generated(n);
}

pub(crate) fn provider(n: u32) {
    TALLY.provider.fetch_add(u64::from(n), Relaxed);
}

pub(crate) fn title_frame() {
    TALLY.frames.fetch_add(1, Relaxed);
}

pub(crate) fn shown() -> u64 {
    TALLY.shown.load(Relaxed)
}

fn spacing(since_start: Duration) -> Duration {
    if since_start < Duration::from_secs(600) {
        Duration::from_secs(10)
    } else {
        Duration::from_secs(60)
    }
}

pub(crate) fn second() {
    static LAST: std::sync::Mutex<Option<(Instant, Instant, [u64; 5])>> =
        std::sync::Mutex::new(None);
    let now = Instant::now();
    let counts = TALLY.counts();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (start, at, before) = *last.get_or_insert((now, now, counts));
    let span = now.duration_since(at);
    if span < spacing(now.duration_since(start)) {
        return;
    }
    *last = Some((start, now, counts));
    drop(last);
    let [calls, taken, shown, frames, provider] =
        [0, 1, 2, 3, 4].map(|k| counts[k].saturating_sub(before[k]));
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "presents over {:.0} s: {calls} calls, {taken} taken ({} occluded, refused or failed), {shown} pictures shown, \
         {frames} title frames, {provider} pictures by the frame generator's provider",
        span.as_secs_f64(),
        calls - taken,
    );
}
