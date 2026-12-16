// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Pending;

const BUDGET_MB: u64 = 3072;
const FLOOR_MB: u64 = 6144;
const SECONDS: u64 = 60;
const BATCH: usize = 512;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_of(std::env::var("KELVAROQ_KEEP_LISTED_AHEAD").ok().as_deref());
        if !on {
            tracing::info!(
                "pipelines: the listed ones with a good blob are left to their first draw \
                 (KELVAROQ_KEEP_LISTED_AHEAD, off unless 1)"
            );
        }
        on
    })
}

fn on_of(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn budget_mb() -> u64 {
    static MB: OnceLock<u64> = OnceLock::new();
    *MB.get_or_init(|| {
        let small = crate::memory::commit::room().small(crate::memory::commit::physical_budgets_on());
        let mb = budget_of(std::env::var("KELVAROQ_KEEP_LISTED_AHEAD_MB").ok().as_deref(), small);
        tracing::info!(
            on = on(),
            budget_mb = mb,
            small_machine = small,
            "pipelines: the listed ones with a good blob are made and kept while the world loads, the private bytes \
             they add bounded (KELVAROQ_KEEP_LISTED_AHEAD, off unless 1; KELVAROQ_KEEP_LISTED_AHEAD_MB, unset {BUDGET_MB}, \
             none on a small machine)"
        );
        mb
    })
}

fn budget_of(asked: Option<&str>, small: bool) -> u64 {
    match asked.and_then(|v| v.trim().parse::<u64>().ok()) {
        Some(mb) => mb,
        None if small => 0,
        None => BUDGET_MB,
    }
}

fn seconds() -> Duration {
    static S: OnceLock<u64> = OnceLock::new();
    Duration::from_secs(*S.get_or_init(|| {
        std::env::var("KELVAROQ_KEEP_LISTED_AHEAD_S")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(SECONDS)
    }))
}

static CANDIDATES: Mutex<Vec<Arc<Pending>>> = Mutex::new(Vec::new());
static FEEDING: AtomicBool = AtomicBool::new(false);
static SPENT: AtomicBool = AtomicBool::new(false);

pub(super) fn candidate(p: &Arc<Pending>) {
    if !on()
        || p.base.is_some()
        || p.computes()
        || SPENT.load(Ordering::Relaxed)
        || budget_mb() == 0
    {
        return;
    }
    CANDIDATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(p.clone());
}

pub(super) fn feeding() -> bool {
    FEEDING.load(Ordering::Acquire)
}

pub(super) fn feed() {
    if !on() || SPENT.load(Ordering::Relaxed) || budget_mb() == 0 {
        return;
    }
    if FEEDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let candidates = std::mem::take(&mut *CANDIDATES.lock().unwrap_or_else(|e| e.into_inner()));
    if candidates.is_empty() {
        FEEDING.store(false, Ordering::Release);
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("kelvaroq-pipelines-kept-ahead".into())
        .spawn(move || {
            run(&candidates);
            FEEDING.store(false, Ordering::Release);
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to make the listed ones ahead");
        FEEDING.store(false, Ordering::Release);
    }
}

fn run(candidates: &[Arc<Pending>]) {
    let began = Instant::now();
    let start = super::slow::memory();
    let budget = budget_mb();
    let limit = seconds();
    let shape: Vec<(u64, bool)> = candidates
        .iter()
        .map(|p| {
            let family = super::family_of(p.shaders.iter().map(|s| (s.stage, s.hash.as_str())));
            (
                family,
                p.graphics.as_ref().is_some_and(|g| g.color_targets() == 0),
            )
        })
        .collect();
    let order = order(&shape);
    let [mut queued, mut passed] = [0u64; 2];
    let mut why = "every one queued";
    let mut now = start;
    for batch in order.chunks(BATCH) {
        for &i in batch {
            let p = &candidates[i];
            if p.finished()
                || p.asked.load(Ordering::Relaxed) != u64::MAX
                || p.shaders.is_empty()
                || super::super::skipped_shader(&p.shaders).is_some()
            {
                passed += 1;
                continue;
            }
            p.ahead.store(true, Ordering::Relaxed);
            super::start(p, super::QUEUED);
            queued += 1;
        }
        while super::WAITING.load(Ordering::Relaxed) > 0
            && !super::pressure::expired()
            && began.elapsed() < limit
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        now = super::slow::memory();
        if super::pressure::expired() {
            why = "memory pressure";
            SPENT.store(true, Ordering::Relaxed);
            break;
        }
        if let Some(reason) = stop(
            now.private.saturating_sub(start.private),
            now.available,
            budget,
            began.elapsed(),
            limit,
        ) {
            why = reason;
            SPENT.store(true, Ordering::Relaxed);
            break;
        }
    }
    tracing::info!(
        candidates = candidates.len(),
        queued,
        passed_over = passed,
        left_to_their_first_draw = candidates.len() as u64 - queued - passed,
        private_mb_grown = now.private.saturating_sub(start.private),
        budget_mb = budget,
        private_mb = now.private,
        available_mb = now.available,
        ms = began.elapsed().as_millis() as u64,
        stop = why,
        "pipelines: listed ones with a good blob made and kept while the world loads (KELVAROQ_KEEP_LISTED_AHEAD)"
    );
}

fn order(shape: &[(u64, bool)]) -> Vec<usize> {
    let mut seen = std::collections::HashSet::new();
    let mut first = Vec::new();
    let mut depth = Vec::new();
    let mut rest = Vec::new();
    for (i, &(family, depth_only)) in shape.iter().enumerate() {
        if seen.insert(family) {
            first.push(i);
        } else if depth_only {
            depth.push(i);
        } else {
            rest.push(i);
        }
    }
    first.extend(depth);
    first.extend(rest);
    first
}

fn stop(
    grown_mb: u64,
    available_mb: u64,
    budget_mb: u64,
    elapsed: Duration,
    limit: Duration,
) -> Option<&'static str> {
    if grown_mb >= budget_mb {
        Some("the budget reached")
    } else if available_mb < FLOOR_MB {
        Some("the PC's available memory under its floor")
    } else if elapsed >= limit {
        Some("the time allowed")
    } else {
        None
    }
}
