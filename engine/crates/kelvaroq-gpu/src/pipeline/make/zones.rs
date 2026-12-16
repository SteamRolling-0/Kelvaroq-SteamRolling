mod atlas;
mod map;
mod plan;
mod residency;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use super::{Pending, background, drawn};
use crate::pipeline::{
    blobs,
    manifest::format::{key_bytes, key_text},
};
use atlas::{Atlas, Key, Observation, Seen};
use plan::{Budget, CREDIT, Plan};
pub(crate) use residency::Lease;
pub(super) use residency::Track;

const IDLE_MS: u64 = 30_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Measure,
    Learn,
    Predict,
}

fn parse(value: Option<&str>, measure: bool) -> Mode {
    match value {
        Some("learn") => Mode::Learn,
        Some("1") => Mode::Predict,
        _ if measure => Mode::Measure,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        parse(
            std::env::var("KELVAROQ_PIPELINE_ZONES").ok().as_deref(),
            std::env::var_os("KELVAROQ_PIPELINE_ZONES_STATS").is_some_and(|v| v == "1"),
        )
    })
}

pub(crate) fn observing() -> bool {
    mode() != Mode::Off && !crate::pipeline::prepare::recording_only()
}

fn learning() -> bool {
    matches!(mode(), Mode::Learn | Mode::Predict) && observing()
}

pub(super) fn active() -> bool {
    mode() == Mode::Predict && observing()
}

fn releasing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    active()
        && *ON.get_or_init(|| {
            std::env::var_os("KELVAROQ_PIPELINE_ZONES_RELEASE").is_some_and(|v| v == "1")
        })
}

pub(crate) fn camera(position: Option<[f32; 3]>) {
    if observing() {
        map::publish(position);
    }
}

fn previous() -> &'static Atlas {
    static START: OnceLock<Atlas> = OnceLock::new();
    START.get_or_init(|| {
        blobs::dir()
            .and_then(|d| Atlas::read(d))
            .unwrap_or_default()
    })
}

static INBOX: Mutex<Vec<Observation>> = Mutex::new(Vec::new());
static LIVE: Mutex<Option<Atlas>> = Mutex::new(None);
static DIRTY: AtomicBool = AtomicBool::new(false);
static SAVING: AtomicBool = AtomicBool::new(false);

fn observe(p: &Pending, seen: Seen) {
    let Some(key) = key_bytes(&p.key) else { return };
    let mut batch = INBOX.lock().unwrap_or_else(|e| e.into_inner());
    if batch.len() < atlas::LIMIT {
        batch.push(Observation {
            key,
            base: p.base.as_ref().and_then(|b| key_bytes(&b.key)),
            seen,
        });
    }
}

fn collect() {
    let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let batch = std::mem::take(&mut *INBOX.lock().unwrap_or_else(|e| e.into_inner()));
    if batch.is_empty() {
        return;
    }
    let atlas = live.get_or_insert_with(|| previous().clone());
    for o in batch {
        atlas.learn(o);
    }
    DIRTY.store(true, Relaxed);
}

pub(in crate::pipeline) fn flush() -> bool {
    if !observing() {
        return false;
    }
    line();
    if learning() {
        collect();
        return true;
    }
    false
}

pub(in crate::pipeline) fn save() {
    SAVING.store(false, Relaxed);
    collect();
    let Some(dir) = blobs::dir() else { return };
    let copy = {
        let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if !DIRTY.swap(false, Relaxed) {
            return;
        }
        live.clone()
    };
    if let Some(atlas) = copy
        && let Err(error) = atlas.write(dir)
    {
        DIRTY.store(true, Relaxed);
        tracing::warn!(%error, "pipeline zones: could not save observations");
    }
}

fn loading_compute(total_mb: u64, dispatched: bool, slow: bool) -> bool {
    total_mb >= 24 * 1024 || dispatched || slow
}

pub(super) fn opening_compute(p: &Pending) -> bool {
    if !active() {
        return false;
    }
    static RAM: OnceLock<u64> = OnceLock::new();
    let ram = *RAM.get_or_init(|| {
        super::emulated_mb().unwrap_or_else(|| crate::memory::commit::room().total_mb)
    });
    let known = key_bytes(&p.key).and_then(|key| previous().entries.get(&key));
    loading_compute(
        ram,
        super::dispatched::earlier().contains(&p.key),
        known.is_some_and(|e| e.compute),
    )
}

pub(super) fn waited(p: &Pending, elapsed: Duration) {
    if elapsed >= super::SLOW_WAIT && learning() && p.computes() {
        observe(p, Seen::Dispatch);
    }
}

static BUDGET: Mutex<Budget> = Mutex::new(Budget {
    count: 0,
    bytes: 0,
    fallback: 0,
});
static OUTSTANDING: AtomicUsize = AtomicUsize::new(0);

fn cap() -> usize {
    drawn::most_kept().min(8192)
}

fn known_count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| previous().entries.values().filter(|e| !e.compute).count())
}

pub(super) fn trained() -> bool {
    active() && known_count() != 0
}

fn reserve(p: &Pending, fallback: bool) -> bool {
    let track = p.track();
    let limit = cap();
    let fallback_limit = fallback.then(|| limit.saturating_sub(known_count()));
    let mut budget = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
    if track.credit.load(Relaxed) != 0 {
        return false;
    }
    let cost = CREDIT.max(track.size.load(Relaxed));
    if !budget.admit(limit, fallback_limit, cost) {
        return false;
    }
    track.fallback.store(fallback, Relaxed);
    track.credit.store(cost, Relaxed);
    true
}

pub(super) fn refund(p: &Pending) {
    let mut budget = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
    let t = p.track();
    let cost = t.credit.swap(0, Relaxed);
    if cost != 0 {
        budget.refund(cost, t.fallback.load(Relaxed));
    }
}

pub(super) fn fallback(p: &Pending) -> bool {
    !trained() || (!previous().entries.contains_key(&p.track().key) && reserve(p, true))
}

pub(super) fn route(p: &Arc<Pending>) -> bool {
    if !trained() || p.computes() {
        return false;
    }
    let Some(key) = key_bytes(&p.key) else {
        return false;
    };
    if previous().variants.contains(&key) {
        let variant = super::shared(Pending::quad_of(p));
        route_one(&variant, variant.track().key);
    }
    route_one(p, key)
}

fn route_one(p: &Arc<Pending>, key: Key) -> bool {
    let Some(entry) = previous().entries.get(&key) else {
        return false;
    };
    if entry.compute {
        return false;
    }
    if entry.general && eligible(p) && super::workers() && reserve(p, false) {
        p.track().forecast();
        p.ahead.store(true, Relaxed);
        super::start(p, super::QUEUED);
    }
    true
}

fn eligible(p: &Pending) -> bool {
    p.queue_state.load(Relaxed) == super::NOT_QUEUED
        && !p.finished()
        && !p.computes()
        && !p.shaders.is_empty()
        && crate::pipeline::skipped_shader(&p.shaders).is_none()
}

fn lookup(key: Key) -> Option<Arc<Pending>> {
    let text = key_text(&key);
    super::SHARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .get(&text)
        .cloned()
}

fn schedule(p: &Arc<Pending>) -> bool {
    if !eligible(p) || !super::workers() || !reserve(p, false) {
        return false;
    }
    let mut queue = super::QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if !enqueue(&mut queue, p) {
        drop(queue);
        refund(p);
        return false;
    }
    super::AVAILABLE.notify_all();
    true
}

fn enqueue(queue: &mut super::Queue, p: &Arc<Pending>) -> bool {
    if !super::Queue::push_background(&mut queue.nearby, p) {
        return false;
    }
    let track = p.track();
    track.forecast();
    track.in_flight.store(true, Relaxed);
    OUTSTANDING.fetch_add(1, Relaxed);
    true
}

pub(super) fn worker_limit(count: usize) -> usize {
    if !active() {
        return count;
    }
    static LOW: AtomicBool = AtomicBool::new(false);
    let margin = crate::memory::commit::room().margin_mb;
    let low = plan::pressure(LOW.load(Relaxed), margin);
    LOW.store(low, Relaxed);
    if low { count.min(2) } else { count }
}

#[derive(Default)]
pub(super) struct Monitor {
    plan: Plan,
    report: u64,
    sweep: u64,
}

impl Monitor {
    pub fn tick(&mut self) {
        if !observing() || super::STOPPING.load(Relaxed) {
            return;
        }
        let now = crate::host::now_ms();
        if learning() {
            collect();
        }
        if now >= self.report + 30_000 {
            self.report = now;
            line();
            if DIRTY.load(Relaxed) && !SAVING.swap(true, Relaxed) && !blobs::save_zones() {
                SAVING.store(false, Relaxed);
            }
        }
        if !active() || !background::phases_were_built() {
            return;
        }
        let view = map::current();
        let refresh = self.plan.view != view || now >= self.plan.refresh;
        let sweep = releasing() && now >= self.sweep + 5000 && view.is_some();
        if refresh || sweep {
            let live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            let atlas = live.as_ref().unwrap_or_else(|| previous());
            if refresh {
                self.plan.rebuild(now, view, atlas);
            }
            if sweep && let Some(view) = view {
                self.sweep = now;
                residency::sweep(now, view, atlas);
            }
        }
        if self.plan.jobs.is_empty() {
            return;
        }
        let margin = crate::memory::commit::room().margin_mb;
        for _ in 0..256 {
            let Some((_, key)) = self.plan.next(now, OUTSTANDING.load(Relaxed), margin) else {
                break;
            };
            if let Some(p) = lookup(key)
                && schedule(&p)
            {
                self.plan.admitted(now);
            }
        }
    }
}

static DRAW: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static BUILT: AtomicU64 = AtomicU64::new(0);
static USED: AtomicU64 = AtomicU64::new(0);
static TITLE_US: AtomicU64 = AtomicU64::new(0);
static WORLD_US: AtomicU64 = AtomicU64::new(0);
static LATE_US: AtomicU64 = AtomicU64::new(0);
static HELD_BYTES: AtomicU64 = AtomicU64::new(0);
static EVICTED: AtomicU64 = AtomicU64::new(0);

pub(super) fn made_here(elapsed: Duration) {
    if observing() {
        let us = elapsed.as_micros() as u64;
        TITLE_US.fetch_add(us, Relaxed);
        if background::phases_were_built() {
            WORLD_US.fetch_add(us, Relaxed);
        }
    }
}

fn line() {
    let [ready, late, unpredicted] = DRAW.each_ref().map(|n| n.load(Relaxed));
    let unused = BUILT.load(Relaxed).saturating_sub(USED.load(Relaxed));
    let held = super::KEPT_FOR_DRAWS.load(Relaxed) + super::KEPT_COMPUTE.load(Relaxed);
    let budget = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
    tracing::info!(
        ready, late, unpredicted,
        title_ms = TITLE_US.load(Relaxed) as f64 / 1000.,
        world_ms = WORLD_US.load(Relaxed) as f64 / 1000.,
        late_wait_ms = LATE_US.load(Relaxed) as f64 / 1000.,
        unused, held, held_blob_bytes = HELD_BYTES.load(Relaxed),
        reserved = budget.count, reserved_bytes = budget.bytes,
        released = EVICTED.load(Relaxed),
        cell = ?map::current().map(|v| v.cell.0),
        "pipeline zones: totals since start"
    );
}
