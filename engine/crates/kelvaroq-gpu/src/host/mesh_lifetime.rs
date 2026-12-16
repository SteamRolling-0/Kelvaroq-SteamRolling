use super::deferred::{Deferred, Step};
use super::flights::{LATE_MOST, Sent};
use super::{Host, HostList};
use crate::memory::shadow::Shadow;
use crate::submission::descriptor::host::HostHeap;
use crate::submission::list::Detached;
use std::fmt::Write;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_AUTO_BREADCRUMB_NODE, D3D12_AUTO_BREADCRUMB_OP as Op,
    D3D12_AUTO_BREADCRUMB_OP_DISPATCHMESH as MESH, D3D12_AUTO_BREADCRUMB_OP_SETMARKER as MARK,
};
use windows::core::Interface;

const MAX_DRAWS: usize = 128;
const MAX_VIEWS: usize = 4;
const MAX_REPORTS: usize = 8;
const MAX_LISTS: usize = 4096;
const MAX_STEPS: usize = 256;

fn chosen(value: Option<&str>) -> bool {
    value == Some("1")
}

fn supported(vendor: u32, device: u32) -> bool {
    vendor == 0x8086 && matches!(device, 0xe20b | 0xe20c)
}

fn requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| chosen(std::env::var("KELVAROQ_ARC_MESH_LIFETIME").ok().as_deref()))
}

pub(super) fn enabled(host: &Host) -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        requested()
            && super::removal::dred_on()
            && host.adapter.as_ref().is_some_and(|adapter| {
                unsafe { adapter.GetDesc1() }.is_ok_and(|d| {
                    let (vendor, device) = super::vendor_profile::posed(d.VendorId, d.DeviceId);
                    supported(vendor, device)
                })
            })
    })
}

fn retained(deferred: &Deferred, mirror: usize) -> Option<bool> {
    if deferred.copies_held.contains_key(&mirror)
        || deferred
            .copies
            .iter()
            .rev()
            .take(MAX_STEPS)
            .any(|step| match step {
                Step::Refresh(copy, ..) | Step::Exact(copy, ..) | Step::GpuWrite(copy, ..) => {
                    Arc::as_ptr(copy) as usize == mirror
                }
                _ => false,
            })
    {
        Some(true)
    } else {
        (deferred.copies.len() <= MAX_STEPS).then_some(false)
    }
}

struct View {
    owner: usize,
    heap: u64,
    heap_id: usize,
    buffer: usize,
    slot: u32,
    start: u64,
    bytes: u64,
    mirror: usize,
    held: Option<bool>,
    shown: Option<bool>,
}

impl View {
    fn contains(&self, address: u64) -> bool {
        address
            .checked_sub(self.start)
            .is_some_and(|offset| offset < self.bytes)
    }
}

#[derive(Default)]
struct Views {
    items: Vec<View>,
    omitted: usize,
}

impl Views {
    fn push(&mut self, make: impl FnOnce() -> Option<View>) {
        if self.items.len() < MAX_VIEWS
            && let Some(view) = make()
        {
            self.items.push(view);
        } else {
            self.omitted += 1;
        }
    }
}

struct Draw {
    marker: usize,
    groups: u32,
    phase: u32,
    views: Views,
}

#[derive(Default)]
struct Recording {
    generation: u64,
    pending: Option<Views>,
    draws: Vec<Draw>,
}

#[derive(Default)]
pub(crate) struct Trace(Mutex<Recording>);

impl Trace {
    pub(super) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Recording::default();
    }

    pub(crate) fn begin(&self) {
        let mut data = self.0.lock().unwrap_or_else(|e| e.into_inner());
        data.pending = (data.draws.len() < MAX_DRAWS).then(Views::default);
    }

    pub(crate) fn cancel(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).pending = None;
    }

    pub(crate) fn bound(
        &self,
        list: &HostList,
        heap: &HostHeap,
        (owner, slot): (usize, u32),
        shadow: &Arc<Shadow>,
        window: impl FnOnce() -> Option<(u64, u64)>,
    ) {
        let mut data = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(views) = &mut data.pending else {
            return;
        };
        views.push(|| {
            let (start, len) = window()?;
            let mirror = Arc::as_ptr(shadow) as usize;
            let buffer = shadow.buffer.as_raw() as usize;
            Some(View {
                owner,
                heap: heap.serial(),
                heap_id: heap.heap.as_raw() as usize,
                buffer,
                slot,
                start,
                bytes: (len / 4).clamp(1, u64::from(u32::MAX)) * 4,
                mirror,
                held: list
                    .deferred
                    .try_lock()
                    .ok()
                    .and_then(|d| retained(&d, mirror)),
                shown: heap.slot_shows_now(slot, buffer),
            })
        });
    }

    pub(crate) fn record(&self, list: &HostList, groups: u32) {
        let marker = list.notes.lock().unwrap_or_else(|e| e.into_inner()).len();
        let mut data = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(views) = data.pending.take() else {
            return;
        };
        data.generation = list.id();
        data.draws.push(Draw {
            marker,
            groups,
            phase: list.markers.phase.load(Ordering::Relaxed),
            views,
        });
    }
}

struct Active {
    raw: usize,
    generation: u64,
    queue: usize,
    submission: u64,
    fence: u64,
    local: usize,
    pass: u32,
    notes: usize,
    trace: Weak<Trace>,
}

#[derive(Default)]
struct Index(Vec<Active>);

static ACTIVE: Mutex<Index> = Mutex::new(Index(Vec::new()));

impl Index {
    fn publish(&mut self, entry: Active) {
        if self.0.len() < LATE_MOST {
            self.0.push(entry);
        }
    }

    fn retire(&mut self, queue: usize, fence: u64) {
        self.0.retain(|a| a.queue != queue || a.fence > fence);
    }

    fn find(&self, raw: usize, queue: usize) -> Option<&Active> {
        let mut entries = self.0.iter().filter(|a| a.raw == raw && a.queue == queue);
        let one = entries.next()?;
        entries.next().is_none().then_some(one)
    }
}

pub(super) fn submitted(host: &Host, sent: &Sent, lists: &[Detached], order: &[usize]) {
    if !enabled(host) {
        return;
    }
    for &local in order {
        let list = lists[local].host();
        if let Some(entry) = Active::capture(list, local, sent.number, sent.queue, sent.fence) {
            ACTIVE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .publish(entry);
        }
    }
}

impl Active {
    fn capture(
        list: &HostList,
        local: usize,
        submission: u64,
        queue: usize,
        fence: u64,
    ) -> Option<Self> {
        let trace = list.mesh_trace.as_ref()?;
        if list.given_up()
            || list.repeat().again
            || trace
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .draws
                .is_empty()
        {
            return None;
        }
        Some(Self {
            raw: list.list.identity(),
            generation: list.id(),
            queue,
            submission,
            fence,
            local,
            pass: list.markers.list.load(Ordering::Relaxed),
            notes: list.notes.lock().unwrap_or_else(|e| e.into_inner()).len(),
            trace: Arc::downgrade(trace),
        })
    }
}

pub(super) fn landed(queue: usize, fence: u64) {
    ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retire(queue, fence);
}

fn marker(history: &[Op], at: usize, notes: usize) -> Option<usize> {
    if history.len() > 65536
        || history.get(at) != Some(&MESH)
        || history.get(at.checked_sub(1)?) != Some(&MARK)
    {
        return None;
    }
    let count = |ops: &[Op]| ops.iter().filter(|&&op| op == MARK).count();
    (count(history) == notes).then(|| count(&history[..at]))
}

fn state(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}

impl Active {
    fn describe(
        &self,
        history: &[Op],
        done: usize,
        host: Option<&HostList>,
        fault: Option<u64>,
    ) -> Option<String> {
        let trace = self.trace.upgrade()?;
        let data = trace.0.try_lock().ok()?;
        if data.generation != self.generation || host.is_some_and(|h| h.id() != self.generation) {
            return None;
        }
        let mut line = format!(
            "submission={} queue={} fence={} list={} generation={} pass={}",
            self.submission, self.queue, self.fence, self.local, self.generation, self.pass
        );
        let deferred = host.and_then(|list| list.deferred.try_lock().ok());
        for at in [Some(done), done.checked_sub(2), done.checked_add(2)]
            .into_iter()
            .flatten()
        {
            if history.get(at) != Some(&MESH) {
                continue;
            }
            let _ = write!(line, " command={at}");
            let Some(draw) = marker(history, at, self.notes)
                .and_then(|n| data.draws.iter().find(|d| d.marker == n))
            else {
                line.push_str(" binding=unknown");
                continue;
            };
            let _ = write!(
                line,
                " marker={} note={} groups={} phase={} omitted={}",
                at - 1,
                draw.marker,
                draw.groups,
                draw.phase,
                draw.views.omitted
            );
            let mut hits = 0;
            for v in &draw.views.items {
                let held = deferred.as_ref().and_then(|d| retained(d, v.mirror));
                let heap_held = deferred.as_ref().map(|d| d.kept_ids.contains(&v.heap_id));
                let shown = crate::submission::descriptor::mesh_slot::shows(
                    v.owner, v.heap, v.slot, v.buffer,
                );
                let hit = fault.map(|va| v.contains(va));
                hits += usize::from(hit == Some(true));
                let _ = write!(
                    line,
                    " [heap={} slot={} srv={:#x}+{:#x} heap_held={} shown={} still_shown={} held={} still_held={} hit={}]",
                    v.heap,
                    v.slot,
                    v.start,
                    v.bytes,
                    state(heap_held),
                    state(v.shown),
                    state(shown),
                    state(v.held),
                    state(held),
                    state(hit)
                );
            }
            let coverage = match (fault, draw.views.omitted, draw.views.items.is_empty(), hits) {
                (Some(_), 0, false, 1) => "one",
                (Some(_), 0, false, 0) => "outside",
                _ => "unknown",
            };
            let _ = write!(line, " bounded_srv={coverage}");
        }
        Some(line)
    }
}

pub(super) struct Report {
    queues: [usize; 2],
    lists: Vec<usize>,
    overflow: bool,
    remaining: usize,
}

impl Report {
    pub(super) fn new(host: &Host) -> Option<Self> {
        enabled(host).then(|| Self::for_host(host))
    }

    fn for_host(host: &Host) -> Self {
        Self {
            queues: host.queues.each_ref().map(|q| q.as_raw() as usize),
            lists: Vec::new(),
            overflow: false,
            remaining: MAX_REPORTS,
        }
    }

    pub(super) fn observe(&mut self, raw: Option<usize>) {
        if let Some(raw) = raw {
            if self.lists.len() < MAX_LISTS {
                self.lists.push(raw);
            } else {
                self.overflow = true;
            }
        }
    }

    pub(super) fn describe(
        &mut self,
        node: &D3D12_AUTO_BREADCRUMB_NODE,
        history: &[Op],
        done: usize,
        runs: &[&HostList],
        fault: Option<u64>,
    ) -> Option<String> {
        if self.remaining == 0 || done == 0 || history.get(done) != Some(&MESH) {
            return None;
        }
        self.remaining -= 1;
        let queue = node.pCommandQueue.as_ref().and_then(|q| {
            let raw = q.as_raw() as usize;
            match self.queues.map(|id| id == raw) {
                [true, false] => Some(0),
                [false, true] => Some(1),
                _ => None,
            }
        });
        let detail = (|| {
            let raw = node.pCommandList.as_ref()?.as_raw() as usize;
            if self.overflow || self.lists.iter().filter(|&&l| l == raw).count() != 1 {
                return None;
            }
            let mut matches = runs.iter().copied().filter(|r| r.list.identity() == raw);
            let host = matches.next();
            if matches.next().is_some() || (host.is_none() && !runs.is_empty()) {
                return None;
            }
            ACTIVE
                .try_lock()
                .ok()?
                .find(raw, queue?)?
                .describe(history, done, host, fault)
        })();
        let detail = detail.unwrap_or_else(|| {
            let queue = queue.map_or_else(|| "unknown".to_owned(), |q| q.to_string());
            format!("queue={queue} submission=unknown binding=unknown")
        });
        Some(format!(
            "mesh lifetime stopped={done}/{} {detail}",
            history.len(),
        ))
    }
}
