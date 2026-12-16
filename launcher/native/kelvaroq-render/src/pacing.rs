// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SAMPLES: usize = 30;

fn timings_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("KELVAROQ_FRAME_TIMINGS").is_some_and(|v| v == "1"))
}

pub fn workload_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("KELVAROQ_WORKLOAD").is_some_and(|v| v == "1"))
}

pub fn start() -> Option<Instant> {
    timings_enabled().then(Instant::now)
}

pub fn start_present() -> Option<Instant> {
    (workload_enabled() || timings_enabled()).then(Instant::now)
}

pub fn workload_queue(frame: u64, draws: u64, drawn: u64, dispatches: u64, dispatched: u64) {
    let _ = writeln!(
        std::io::stderr().lock(),
        "KELVAROQ_QUEUE_TOTAL frame={frame} draws={draws} drawn={drawn} dispatches={dispatches} dispatched={dispatched}"
    );
}

pub fn workload_bind(frame: u64, guest_token: u64, mesh: &str, pixel: &str) {
    let _ = writeln!(
        std::io::stderr().lock(),
        "KELVAROQ_MESH_BIND frame={frame} guest_token={guest_token} mesh={mesh} pixel={pixel}"
    );
}

fn exact_interval(
    previous: &mut Option<(u64, Instant)>,
    frame: u64,
    end: Instant,
    status: i32,
) -> Option<Duration> {
    if status != 0 {
        *previous = None;
        return None;
    }
    let (before, time) = previous.replace((frame, end))?;
    if before.checked_add(1) != Some(frame) {
        return None;
    }
    end.checked_duration_since(time)
}

#[derive(Default)]
struct Waits {
    count: u64,
    requested: Duration,
    elapsed: Duration,
}

#[derive(Default)]
struct Window {
    previous: Option<(u64, Instant)>,
    first_frame: u64,
    intervals: Vec<Duration>,
    dxgi: Duration,
    waits: Waits,
}

struct Report {
    first: u64,
    last: u64,
    p50: Duration,
    p95: Duration,
    p99: Duration,
    dxgi: Duration,
    waits: Waits,
}

impl Window {
    fn wait(&mut self, requested: Duration, elapsed: Duration) {
        if self.previous.is_some() {
            self.waits.count += 1;
            self.waits.requested += requested;
            self.waits.elapsed += elapsed;
        }
    }

    fn present(&mut self, frame: u64, start: Instant, end: Instant, status: i32) -> Option<Report> {
        if status != 0 {
            *self = Self::default();
            return None;
        }
        let (previous_frame, previous_time) = self.previous.replace((frame, end))?;
        if self.intervals.is_empty() {
            self.first_frame = previous_frame;
        }
        self.intervals.push(end.duration_since(previous_time));
        self.dxgi += end.duration_since(start);
        if self.intervals.len() < SAMPLES {
            return None;
        }
        self.intervals.sort_unstable();
        let percentile = |p: usize| self.intervals[(p * SAMPLES).div_ceil(100) - 1];
        let report = Report {
            first: self.first_frame,
            last: frame,
            p50: percentile(50),
            p95: percentile(95),
            p99: percentile(99),
            dxgi: std::mem::take(&mut self.dxgi),
            waits: std::mem::take(&mut self.waits),
        };
        self.intervals.clear();
        Some(report)
    }
}

fn window() -> std::sync::MutexGuard<'static, Window> {
    static WINDOW: OnceLock<Mutex<Window>> = OnceLock::new();
    WINDOW
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn wait(requested: Duration, elapsed: Duration) {
    window().wait(requested, elapsed);
}

pub fn present(frame: u64, start: Instant, end: Instant, status: i32) {
    if workload_enabled() {
        static PREVIOUS: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
        let mut previous = PREVIOUS.lock().unwrap_or_else(|e| e.into_inner());
        let interval = exact_interval(&mut previous, frame, end, status);
        if status == 0 {
            let mut sink = std::io::stderr().lock();
            if let Some(delta) = interval {
                let _ = writeln!(
                    sink,
                    "KELVAROQ_PRESENT frame={frame} interval_us={}",
                    delta.as_micros()
                );
            } else {
                let _ = writeln!(sink, "KELVAROQ_PRESENT frame={frame}");
            }
        }
    }
    if !timings_enabled() {
        return;
    }
    let sample = window().present(frame, start, end, status);
    if let Some(r) = sample {
        let _ = writeln!(
            std::io::stderr().lock(),
            "KELVAROQ_FRAME_TIMINGS frames={}..{} samples={} cpu_present_p50_us={} cpu_present_p95_us={} cpu_present_p99_us={} dxgi_call_sum_us={} waits={} wait_requested_sum_us={} wait_elapsed_sum_us={}",
            r.first,
            r.last,
            SAMPLES,
            r.p50.as_micros(),
            r.p95.as_micros(),
            r.p99.as_micros(),
            r.dxgi.as_micros(),
            r.waits.count,
            r.waits.requested.as_micros(),
            r.waits.elapsed.as_micros()
        );
    }
}
