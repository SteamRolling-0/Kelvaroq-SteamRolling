use super::atlas::{Atlas, Key, Seen};
use super::map::{self, View};
use super::{BUDGET, BUILT, DRAW, EVICTED, HELD_BYTES, IDLE_MS, OUTSTANDING, USED};
use crate::pipeline::make::{self, HostPipeline, Pending};
use std::ops::Deref;
use std::sync::atomic::{
    AtomicBool, AtomicU8, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

pub(crate) enum Lease<'a> {
    Permanent(&'a HostPipeline),
    Pinned(Arc<HostPipeline>),
}

impl Deref for Lease<'_> {
    type Target = HostPipeline;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Permanent(p) => p,
            Self::Pinned(p) => p,
        }
    }
}

const QUEUED: u8 = 1;
const DONE: u8 = 2;
const USED_ONCE: u8 = 3;

#[derive(Default)]
pub(in crate::pipeline::make) struct Track {
    pub(super) key: Key,
    last_frame: OnceLock<AtomicU64>,
    last_ms: AtomicU64,
    frames: AtomicU64,
    mapped: AtomicBool,
    common: AtomicBool,
    prediction: AtomicU8,
    pub(super) in_flight: AtomicBool,
    pub(super) credit: AtomicU64,
    pub(super) fallback: AtomicBool,
    pub(super) size: AtomicU64,
    readers: RwLock<()>,
    host: Mutex<Option<Arc<HostPipeline>>>,
    resident: AtomicBool,
}

impl Pending {
    pub(in crate::pipeline::make) fn track(&self) -> &Track {
        self.zones.get_or_init(|| {
            Box::new(Track {
                key: super::key_bytes(&self.key).unwrap_or_default(),
                ..Track::default()
            })
        })
    }

    pub(in crate::pipeline::make) fn resident(&self) -> bool {
        self.zones.get().is_some_and(|t| t.resident.load(Acquire))
    }

    pub(in crate::pipeline::make) fn finished(&self) -> bool {
        self.made.get().is_some() || self.resident()
    }

    pub(in crate::pipeline::make) fn scheduled(&self) -> bool {
        self.zones.get().is_some_and(|t| {
            t.in_flight.load(Relaxed) || (self.ahead.load(Relaxed) && t.credit.load(Relaxed) != 0)
        })
    }

    pub(in crate::pipeline) fn acquire(self: &Arc<Self>) -> Option<Lease<'_>> {
        if !super::observing() || self.live {
            return make::ready(self).map(Lease::Permanent);
        }
        let track = self.track();
        let movable = super::releasing() && !self.computes();
        let _guard = movable.then(|| track.readers.read().unwrap_or_else(|e| e.into_inner()));
        track.record(self, crate::submission::frame::current());
        let wait = (!self.finished() && (self.computes() || self.scheduled()))
            .then(std::time::Instant::now);
        let host = make::ready(self);
        if let Some(start) = wait {
            if self.computes() {
                super::waited(self, start.elapsed());
            } else {
                super::LATE_US.fetch_add(start.elapsed().as_micros() as u64, Relaxed);
            }
        }
        if movable && host.is_none() {
            return track
                .host
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .map(Lease::Pinned);
        }
        host.map(Lease::Permanent)
    }

    pub(in crate::pipeline::make) fn publish(&self, made: Option<HostPipeline>) {
        if !super::observing() || self.live {
            let _ = self.made.set(made);
            return;
        }
        let t = self.track();
        let success = made.is_some();
        if success {
            let size = crate::pipeline::blobs::last_size();
            t.size.store(size, Relaxed);
            HELD_BYTES.fetch_add(size, Relaxed);
            if t.credit.load(Relaxed) != 0 && size > super::CREDIT {
                let mut budget = BUDGET.lock().unwrap_or_else(|e| e.into_inner());
                let reserved = t.credit.load(Relaxed);
                if reserved != 0 {
                    t.credit.store(size, Relaxed);
                    budget.bytes = budget.bytes - reserved + size;
                }
            }
        } else {
            super::refund(self);
        }
        match made {
            Some(host) if super::releasing() && !self.computes() => {
                let mut slot = t.host.lock().unwrap_or_else(|e| e.into_inner());
                t.last_ms.fetch_max(crate::host::now_ms().max(1), Relaxed);
                *slot = Some(Arc::new(host));
                t.resident.store(true, Release);
            }
            result => {
                let _ = self.made.set(result);
            }
        }
        if success
            && t.prediction
                .compare_exchange(QUEUED, DONE, Relaxed, Relaxed)
                .is_ok()
        {
            BUILT.fetch_add(1, Relaxed);
        }
        if t.in_flight.swap(false, Relaxed) {
            OUTSTANDING.fetch_sub(1, Relaxed);
        }
    }
}

impl Track {
    pub(super) fn forecast(&self) {
        self.prediction.store(QUEUED, Relaxed);
    }

    fn record(&self, p: &Pending, frame: u64) {
        let last = self.last_frame.get_or_init(|| AtomicU64::new(u64::MAX));
        if last.load(Relaxed) == frame || last.swap(frame, Relaxed) == frame {
            return;
        }
        let count = self.frames.fetch_add(1, Relaxed);
        if p.computes() {
            if count == 0 && super::learning() {
                super::observe(p, Seen::Dispatch);
            }
            return;
        }
        let now = crate::host::now_ms().max(1);
        let previous = self.last_ms.fetch_max(now, Relaxed);
        let phase = self.prediction.swap(USED_ONCE, Relaxed);
        if phase == DONE {
            USED.fetch_add(1, Relaxed);
        }
        if count == 0 {
            let kind = match phase {
                DONE => 0,
                QUEUED => 1,
                _ if p.kept_drawn.load(Relaxed) || p.ahead.load(Relaxed) => {
                    usize::from(!p.available())
                }
                _ => 2,
            };
            DRAW[kind].fetch_add(1, Relaxed);
        }
        if !super::learning() || self.common.load(Relaxed) {
            return;
        }
        let world = make::background::phases_were_built();
        if !world || (frame >= 300 && count + 1 >= frame.div_ceil(2)) {
            if !self.common.swap(true, Relaxed) {
                super::observe(p, Seen::Common);
            }
        } else if let Some(cell) = self.location(
            map::current(),
            now.saturating_sub(previous),
            matches!(phase, DONE | QUEUED),
        ) {
            super::observe(p, Seen::Draw(cell));
        }
    }

    pub(super) fn location(
        &self,
        view: Option<View>,
        idle: u64,
        predicted: bool,
    ) -> Option<map::Cell> {
        if idle >= IDLE_MS || predicted {
            self.mapped.store(false, Relaxed);
        }
        let cell = view?.cell;
        (!self.mapped.swap(true, Relaxed)).then_some(cell)
    }
}

pub(super) fn sweep(now: u64, view: View, atlas: &Atlas) {
    for (&key, entry) in &atlas.entries {
        if !entry.may_release(view, IDLE_MS) {
            continue;
        }
        let Some(p) = super::lookup(key) else {
            continue;
        };
        if p.computes() || !p.resident() {
            continue;
        }
        let t = p.track();
        let Ok(_exclusive) = t.readers.try_write() else {
            continue;
        };
        if t.common.load(Relaxed)
            || !entry.may_release(view, now.saturating_sub(t.last_ms.load(Relaxed)))
        {
            continue;
        }
        let host = {
            let _queue = make::QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            let mut slot = t.host.lock().unwrap_or_else(|e| e.into_inner());
            let Some(host) = slot.take() else { continue };
            t.resident.store(false, Release);
            p.asked.store(u64::MAX, Relaxed);
            p.ahead.store(false, Relaxed);
            p.kept_drawn.store(false, Relaxed);
            p.queue_state.store(make::NOT_QUEUED, Relaxed);
            host
        };
        super::refund(&p);
        make::KEPT_FOR_DRAWS.fetch_sub(1, Relaxed);
        HELD_BYTES.fetch_sub(t.size.load(Relaxed), Relaxed);
        EVICTED.fetch_add(1, Relaxed);
        drop(_exclusive);
        drop(host);
    }
}
