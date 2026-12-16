use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static INTERVAL_US: AtomicU64 = AtomicU64::new(0);
static JOINS: AtomicU64 = AtomicU64::new(0);
static BACKLOG: AtomicU64 = AtomicU64::new(0);
static IDLE: AtomicU64 = AtomicU64::new(0);
static IDLE_NS: AtomicU64 = AtomicU64::new(0);
static TARGETS: AtomicU64 = AtomicU64::new(0);
static EXTRA: AtomicU64 = AtomicU64::new(0);
static PROBES: AtomicU64 = AtomicU64::new(0);
static HITS: AtomicU64 = AtomicU64::new(0);
static CPU_TICKS: AtomicU64 = AtomicU64::new(0);
static UNTIMED: AtomicU64 = AtomicU64::new(0);

pub fn enable() {
    ACTIVE.store(true, Relaxed);
}

pub fn join(elapsed: Duration, queued: bool, stranded: bool, targets: u32, additional: u32) {
    JOINS.fetch_add(1, Relaxed);
    if queued {
        BACKLOG.fetch_add(1, Relaxed);
    }
    if stranded {
        IDLE.fetch_add(1, Relaxed);
        IDLE_NS.fetch_add(elapsed.as_nanos() as u64, Relaxed);
        TARGETS.fetch_add(u64::from(targets), Relaxed);
        EXTRA.fetch_add(u64::from(additional), Relaxed);
    }
}

pub fn probe(hit: bool, ticks: Option<u64>) {
    PROBES.fetch_add(1, Relaxed);
    if hit {
        HITS.fetch_add(1, Relaxed);
    }
    if let Some(ticks) = ticks {
        CPU_TICKS.fetch_add(ticks, Relaxed);
    } else {
        UNTIMED.fetch_add(1, Relaxed);
    }
}

pub(super) fn tick(elapsed: Duration) {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let us = elapsed.as_micros() as u64;
    if INTERVAL_US.fetch_add(us, Relaxed) + us < 5_000_000 {
        return;
    }
    tracing::info!(
        interval_ms = INTERVAL_US.swap(0, Relaxed) / 1000,
        joins = JOINS.swap(0, Relaxed),
        queued_joins = BACKLOG.swap(0, Relaxed),
        queued_with_idle = IDLE.swap(0, Relaxed),
        queued_with_idle_us = IDLE_NS.swap(0, Relaxed) / 1000,
        worker_targets = TARGETS.swap(0, Relaxed),
        workers_requested = EXTRA.swap(0, Relaxed),
        probes = PROBES.swap(0, Relaxed),
        satisfied = HITS.swap(0, Relaxed),
        probe_cpu_us = CPU_TICKS.swap(0, Relaxed) / 10,
        missing_cpu_samples = UNTIMED.swap(0, Relaxed),
        "guest waits"
    );
}
