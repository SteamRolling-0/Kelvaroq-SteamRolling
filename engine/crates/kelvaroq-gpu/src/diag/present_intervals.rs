// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod stats;

use super::present_times::Chain;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;

const POLL: Duration = Duration::from_micros(250);

const MOST_BETWEEN_READS: u32 = 4;

const EVERY: Duration = Duration::from_secs(5);

const LONGEST_MS: f64 = 250.0;

const SHORT_MS: f64 = 4.0;

fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED
        .get_or_init(|| std::env::var("KELVAROQ_PRESENT_INTERVALS").is_ok_and(|v| v.trim() == "1"))
}

static CHAIN: Mutex<Option<Chain>> = Mutex::new(None);

pub(crate) fn detach() {
    *CHAIN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(crate) fn watch(swap_chain: &IDXGISwapChain3) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if !asked() {
        return;
    }
    *CHAIN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Chain(swap_chain.clone()));
    STARTED.get_or_init(|| {
        match std::thread::Builder::new()
            .name("kelvaroq-present-intervals".into())
            .spawn(measure)
        {
            Ok(_) => tracing::info!(
                "present intervals: measured every 5 s (KELVAROQ_PRESENT_INTERVALS=1)"
            ),
            Err(e) => tracing::warn!(error = %e, "present intervals: no thread"),
        }
    });
}

fn measure() {
    let read = || {
        let chain = CHAIN.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { chain.as_ref()?.0.GetLastPresentCount() }.ok()
    };
    let mut last_count = read();
    let mut last_at: Option<Instant> = None;
    let mut turns = stats::Turns::default();
    let mut line_at = Instant::now();
    loop {
        std::thread::sleep(POLL);
        let now = Instant::now();
        if let Some(count) = read()
            && Some(count) != last_count
        {
            let new = last_count.map_or(1, |last| count.wrapping_sub(last).max(1));
            if let Some(at) = last_at.filter(|_| new <= MOST_BETWEEN_READS) {
                let each = now.duration_since(at).as_secs_f64() * 1000.0 / f64::from(new);
                for _ in 0..new {
                    turns.push(each, LONGEST_MS);
                }
            }
            last_count = Some(count);
            last_at = Some(now);
        }
        if now.duration_since(line_at) >= EVERY {
            line_at = now;
            say(&turns);
            turns.clear();
        }
    }
}

fn say(turns: &stats::Turns) {
    if turns.all.is_empty() {
        return;
    }
    let all = stats::figures(&turns.all);
    let (first, second) = (
        stats::figures(&turns.turns[0]),
        stats::figures(&turns.turns[1]),
    );
    let ratio = if second.p50 > 0.0 {
        first.p50 / second.p50
    } else {
        0.0
    };
    tracing::info!(
        presents = all.count,
        mean_ms = format_args!("{:.2}", all.mean),
        spread_ms = format_args!("{:.2}", all.spread),
        p50_ms = format_args!("{:.2}", all.p50),
        p95_ms = format_args!("{:.2}", all.p95),
        p99_ms = format_args!("{:.2}", all.p99),
        longest_ms = format_args!("{:.2}", all.max),
        short_percent = format_args!("{:.1}", stats::share_below(&turns.all, SHORT_MS) * 100.0),
        first_p50_ms = format_args!("{:.2}", first.p50),
        first_spread_ms = format_args!("{:.2}", first.spread),
        first_p99_ms = format_args!("{:.2}", first.p99),
        second_p50_ms = format_args!("{:.2}", second.p50),
        second_spread_ms = format_args!("{:.2}", second.spread),
        second_p99_ms = format_args!("{:.2}", second.p99),
        turn_ratio = format_args!("{ratio:.2}"),
        pauses = turns.paused,
        "present intervals since the last line"
    );
}
