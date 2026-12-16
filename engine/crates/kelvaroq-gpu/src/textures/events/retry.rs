use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU16, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock};

use super::{
    DeferredRead, Hosted, QueuedUpload, ReadState, Shape, TextureTracker, View, address,
    invalidate_views, with_drain_work, with_tracker,
};
use crate::submission::frame;

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("KELVAROQ_VEHICLE_LOD_RETRY").is_none_or(|v| v != "0"));
    *ON
}

const CAPACITY: usize = 256;
const INTERVAL: u64 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Cause {
    Creation,
    Upload,
    Pages,
}

fn refusal(state: &ReadState) -> Option<Cause> {
    match state {
        ReadState::Refused(cause) => Some(*cause),
        ReadState::Read(Some(_), _, true) | ReadState::Captured(_, true) => Some(Cause::Pages),
        _ => None,
    }
}

static COUNT: AtomicUsize = AtomicUsize::new(0);
static WATCH: [AtomicU16; 2048] = [const { AtomicU16::new(0) }; 2048];

fn bucket(at: u64) -> &'static AtomicU16 {
    &WATCH[((at >> 8) ^ (at >> 16) ^ (at >> 24)) as usize % WATCH.len()]
}

struct Ticket {
    serial: u64,
    cause: Cause,
    next: u64,
    drawn: Option<u64>,
}

#[derive(Default)]
pub(super) struct Pending(BTreeMap<u64, Ticket>);

impl Pending {
    pub(super) fn forget(&mut self, at: u64) {
        if !self.0.is_empty() && self.0.remove(&at).is_some() {
            bucket(at).fetch_sub(1, Relaxed);
            COUNT.fetch_sub(1, Relaxed);
        }
    }

    fn register(&mut self, at: u64, serial: u64, cause: Cause, now: u64) {
        let ticket = Ticket {
            serial,
            cause,
            next: now.saturating_add(INTERVAL),
            drawn: None,
        };
        if self.0.insert(at, ticket).is_none() {
            bucket(at).fetch_add(1, Relaxed);
            COUNT.fetch_add(1, Relaxed);
        }
    }

    fn due(&mut self, now: u64) -> Option<(u64, u64, Cause)> {
        let (&at, ticket) = self
            .0
            .iter_mut()
            .filter(|(_, t)| t.next <= now && t.drawn.is_some_and(|f| f.saturating_add(1) >= now))
            .min_by_key(|(_, t)| t.next)?;
        ticket.next = now.saturating_add(INTERVAL);
        Some((at, ticket.serial, ticket.cause))
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        for &at in self.0.keys() {
            bucket(at).fetch_sub(1, Relaxed);
        }
        COUNT.fetch_sub(self.0.len(), Relaxed);
    }
}

impl TextureTracker {
    pub(super) fn stop_retry(&mut self, at: u64) -> Option<u64> {
        let e = self.entries.get_mut(&at)?;
        e.retry_source = false;
        if !self.retries.0.contains_key(&at) {
            return None;
        }
        if e.hosted.ready() {
            self.retries.forget(at);
        } else {
            self.clear_address(at);
            invalidate_views(at);
        }
        Some(at)
    }

    fn finish_read(&mut self, late: &DeferredRead, cause: Option<Cause>, now: u64) {
        let at = late.address;
        let Some(entry) = self.entries.get(&at) else {
            return;
        };
        if !Arc::ptr_eq(&entry.hosted, &late.hosted) || entry.hosted.queued.load(Relaxed) != 0 {
            return;
        }
        if !entry.retry_source {
            if entry.hosted.unmade() {
                self.clear_address(at);
                invalidate_views(at);
            }
            return;
        }
        let serial = entry.serial;
        let Some(cause) = cause else {
            self.retries.forget(at);
            return;
        };
        if self.retries.0.len() == CAPACITY && !self.retries.0.contains_key(&at) {
            // Evict the least recently seen failure. Only creation failures hold an
            // extra entry compared with normal registry lifetime.
            if let Some((&old, _)) = self.retries.0.iter().min_by_key(|(_, t)| (t.drawn, t.next)) {
                self.retries.forget(old);
                if self.entries.get(&old).is_some_and(|e| e.hosted.unmade()) {
                    self.clear_address(old);
                    invalidate_views(old);
                }
            }
        }
        self.retries.register(at, serial, cause, now);
    }

    fn observe(&mut self, at: u64, desc: &[u32; 14], now: u64) {
        if let Some(t) = self.retries.0.get_mut(&at)
            && let Some(e) = self.entries.get(&at)
            && t.serial == e.serial
            && e.key == crate::textures::resource::placed_desc_key(desc)
        {
            t.drawn = Some(now);
        }
    }

    fn candidate(&mut self, now: u64) -> Option<Candidate> {
        let (at, serial, cause) = self.retries.due(now)?;
        let e = self.entries.get(&at)?;
        (e.serial == serial && e.hosted.queued.load(Relaxed) == 0).then(|| Candidate {
            at,
            serial,
            cause,
            shape: e.shape.clone(),
            hosted: e.hosted.clone(),
        })
    }

    fn resume(&mut self, c: Candidate, now: u64) -> Option<QueuedUpload> {
        let t = self.retries.0.get(&c.at)?;
        let e = self.entries.get_mut(&c.at)?;
        if t.serial != c.serial
            || e.serial != c.serial
            || !Arc::ptr_eq(&e.hosted, &c.hosted)
            || e.hosted.queued.load(Relaxed) != 0
        {
            return None;
        }
        if e.hosted.unmade() {
            let fresh = Arc::new(Hosted::described(
                e.hosted.desc,
                e.hosted.title,
                e.hosted.kind,
            ));
            fresh.attach_entry();
            e.hosted.detach_entry();
            e.hosted = fresh;
            invalidate_views(c.at);
        }
        e.hosted.queued.fetch_add(1, Relaxed);
        Some(QueuedUpload {
            late: DeferredRead::new(e.hosted.clone(), c.shape, c.at),
            frame: now,
        })
    }
}

struct Candidate {
    at: u64,
    serial: u64,
    cause: Cause,
    shape: Arc<Shape>,
    hosted: Arc<Hosted>,
}

impl Candidate {
    fn available(&self, mut readable: impl FnMut(usize, usize) -> bool) -> bool {
        self.cause != Cause::Pages
            || self.shape.runs.iter().all(|&(offset, len)| {
                self.at.checked_add(offset).is_some_and(|p| {
                    p.checked_add(len).is_some() && readable(p as usize, len as usize)
                })
            })
    }
}

pub(super) fn finished(late: &DeferredRead, state: &ReadState) {
    let cause = refusal(state);
    if cause.is_none() && (COUNT.load(Relaxed) == 0 || bucket(late.address).load(Relaxed) == 0) {
        return;
    }
    if !enabled() || late.address == 0 || crate::textures::mips::is_handle(late.address) {
        return;
    }
    with_tracker(|r| r.finish_read(late, cause, frame::current()));
    if let Some(reason) = cause
        && crate::overlay::perf::visible()
    {
        REFUSED[reason as usize].fetch_add(1, Relaxed);
        if crate::memory::commit::margin::pressed() {
            PRESSURE.fetch_add(1, Relaxed);
        }
    }
}

pub(crate) fn drawn(view: &View) {
    if COUNT.load(Relaxed) == 0 {
        return;
    }
    drawn_at(view, frame::current);
}

fn drawn_at(view: &View, now: impl FnOnce() -> u64) {
    let View::Placed(false, resource, desc) = view else {
        return;
    };
    let at = address(desc);
    if resource[0] != super::DIMENSION_BUFFER
        && at != 0
        && !crate::textures::mips::is_handle(at)
        && bucket(at).load(Relaxed) != 0
    {
        with_tracker(|r| r.observe(at, resource, now()));
    }
}

fn first_drain(next: &AtomicU64, now: u64) -> bool {
    next.fetch_max(now.saturating_add(1), Relaxed) <= now
}

pub(super) fn schedule() {
    if COUNT.load(Relaxed) != 0 {
        schedule_at(frame::current());
    }
}

fn schedule_at(now: u64) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if !first_drain(&NEXT, now) {
        return;
    }
    let Some(c) = with_tracker(|r| r.candidate(now)) else {
        return;
    };
    if crate::textures::resource::object_at(c.at).is_some()
        || !c.available(|p, len| crate::textures::host_copies::committed(p as *const u8, len))
    {
        return;
    }
    let cause = c.cause;
    let queued = with_tracker(|r| {
        let Some(upload) = r.resume(c, now) else {
            return false;
        };
        with_drain_work(|q| q.uploads.push(upload));
        true
    });
    if queued && crate::overlay::perf::visible() {
        RETRIES[cause as usize].fetch_add(1, Relaxed);
    }
}

static REFUSED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static RETRIES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static PRESSURE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn report() {
    if !crate::overlay::perf::visible() {
        return;
    }
    let [creation, upload, pages] = REFUSED.each_ref().map(|n| n.swap(0, Relaxed));
    let [retry_creation, retry_upload, retry_pages] =
        RETRIES.each_ref().map(|n| n.swap(0, Relaxed));
    let retries = retry_creation + retry_upload + retry_pages;
    let under_commit_pressure = PRESSURE.swap(0, Relaxed);
    if (creation | upload | pages | retries | under_commit_pressure) != 0 {
        tracing::info!(
            creation,
            upload,
            pages,
            retries,
            retry_creation,
            retry_upload,
            retry_pages,
            under_commit_pressure,
            "placed texture refusals and retries"
        );
    }
}
