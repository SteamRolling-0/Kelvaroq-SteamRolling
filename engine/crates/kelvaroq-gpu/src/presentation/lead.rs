// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const KEPT: usize = 8;

pub const MOST_WAIT: Duration = Duration::from_millis(50);

static PRESENTS: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());

static TICKS: AtomicU64 = AtomicU64::new(0);
static LEAD_SUM: AtomicU64 = AtomicU64::new(0);
static LEAD_MAX: AtomicU64 = AtomicU64::new(0);
static WAITED: AtomicU64 = AtomicU64::new(0);
static WAITED_US: AtomicU64 = AtomicU64::new(0);

pub(crate) fn presented(submission: u64) {
    remember(&mut PRESENTS.lock().unwrap_or_else(PoisonError::into_inner), submission);
}

pub fn remember(presents: &mut VecDeque<u64>, submission: u64) {
    if presents.len() == KEPT {
        presents.pop_front();
    }
    presents.push_back(submission);
}

pub fn lead_of(presents: &VecDeque<u64>, finished: u64) -> u64 {
    presents.iter().filter(|&&submission| submission > finished).count() as u64
}

pub fn bound_target(presents: &VecDeque<u64>, finished: u64, most: u64) -> Option<u64> {
    let on_card: Vec<u64> = presents.iter().copied().filter(|&s| s > finished).collect();
    let over = on_card.len().checked_sub(most as usize).filter(|&n| n > 0)?;
    Some(on_card[over - 1])
}

pub fn bound_by(value: Option<&str>) -> Option<u64> {
    value?.trim().parse::<u64>().ok().filter(|n| (1..=3).contains(n))
}

fn bound() -> Option<u64> {
    static BOUND: OnceLock<Option<u64>> = OnceLock::new();
    *BOUND.get_or_init(|| {
        let bound = bound_by(std::env::var("KELVAROQ_FG_LEAD").ok().as_deref());
        if let Some(most) = bound {
            tracing::warn!(
                most,
                "frame lead: under the layer's own frame generation a game tick waits until at most {most} of the \
                 title's presented frames are on the card (KELVAROQ_FG_LEAD, a card test's switch)"
            );
        }
        bound
    })
}

fn layer_generates() -> bool {
    use crate::presentation::framegen::{dlssfg, streamline, xefg};
    dlssfg::generated_each() > 0 && !streamline::live() && !xefg::live()
}

pub fn at_tick() {
    let finished = crate::host::finished();
    let (lead, target) = {
        let presents = PRESENTS.lock().unwrap_or_else(PoisonError::into_inner);
        let target = match bound() {
            Some(most) if layer_generates() => bound_target(&presents, finished, most),
            _ => None,
        };
        (lead_of(&presents, finished), target)
    };
    TICKS.fetch_add(1, Relaxed);
    LEAD_SUM.fetch_add(lead, Relaxed);
    LEAD_MAX.fetch_max(lead, Relaxed);
    let Some(target) = target else { return };
    let _zone = kelvaroq_tracy::zone!("frame lead: the tick waits for the card");
    let began = Instant::now();
    while crate::host::finished() < target && began.elapsed() < MOST_WAIT {
        std::thread::sleep(Duration::from_micros(200));
    }
    WAITED.fetch_add(1, Relaxed);
    WAITED_US.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
}

pub(crate) fn line() {
    let ticks = TICKS.swap(0, Relaxed);
    if ticks == 0 {
        return;
    }
    let waited = WAITED.swap(0, Relaxed);
    tracing::debug!(
        "frame lead since the last line: {} game ticks, the title's presented frames still on the card at a tick's \
         start {:.2} on average, {} at most; ticks that waited for the bound {} ({:.2} ms on average)",
        ticks,
        LEAD_SUM.swap(0, Relaxed) as f64 / ticks as f64,
        LEAD_MAX.swap(0, Relaxed),
        waited,
        WAITED_US.swap(0, Relaxed) as f64 / 1e3 / waited.max(1) as f64,
    );
}
