use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{D3D12_COMMAND_LIST_TYPE_COMPUTE, ID3D12CommandList};

use super::{Host, HostList};
use crate::memory::card_budget;
use crate::submission::queue::host_queues::other;

const CAPACITY: usize = 32;
const LIST_LIMIT: usize = 64;
const PRIMARY: &str = "[compute 3592426e3e9142d8]";
const IRRADIANCE: &str = "[compute b58eb3ca6ee46427]";

static TRACE: OnceLock<Box<Recorder>> = OnceLock::new();

fn selected(value: Option<&str>, vendor: u32, device: u32) -> bool {
    value == Some("1") && vendor == 0x1002 && matches!(device, 0x744c | 0x7480)
}

pub(super) fn start(vendor: u32, device: u32) {
    let value = std::env::var("KELVAROQ_RDNA3_BATCH_LIFETIME").ok();
    if selected(value.as_deref(), vendor, device) {
        TRACE.get_or_init(Box::default);
    }
}

pub(super) fn active() -> Option<&'static Recorder> {
    TRACE.get().map(Box::as_ref)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Stall,
    Resume,
    Loss,
}

#[derive(Default, Clone, Copy)]
struct Holdings {
    uploads: usize,
    kept: usize,
    held: usize,
    mirrors: usize,
    textures: usize,
    chunks: usize,
    structures: [usize; 3],
    partial: bool,
    primary: Option<(usize, u32)>,
    irradiance: Option<(usize, u32)>,
    recording: u64,
    cleared_at: Option<u64>,
}

impl Holdings {
    fn sample(&mut self, runs: &[&HostList]) {
        self.partial = runs.len() > LIST_LIMIT;
        for (index, list) in runs.iter().take(LIST_LIMIT).enumerate() {
            if let Ok(d) = list.deferred.try_lock() {
                self.uploads += d.uploads.len();
                self.kept += d.kept.len();
                self.held += d.held.len();
                self.mirrors += d.copies_held.len();
            } else {
                self.partial = true;
            }
            if let Ok(named) = list.named.try_lock() {
                self.textures += named.len();
            } else {
                self.partial = true;
            }
            if let Ok(scratch) = list.scratch.try_lock() {
                self.chunks += scratch.chunks.len();
            } else {
                self.partial = true;
            }
            if let Ok(access) = list.structures.try_lock() {
                for (total, count) in self.structures.iter_mut().zip(access.counts()) {
                    *total += count;
                }
            } else {
                self.partial = true;
            }
            if index == 0 {
                self.recording = list.id();
            }
            if let Ok(names) = list.pipelines.try_lock() {
                let primary = names.contains(PRIMARY);
                let irradiance = names.contains(IRRADIANCE);
                if (primary || irradiance) && self.primary.is_none() && self.irradiance.is_none() {
                    self.recording = list.id();
                }
                if primary {
                    self.primary
                        .get_or_insert((index, list.markers.list.load(Relaxed)));
                }
                if irradiance {
                    self.irradiance
                        .get_or_insert((index, list.markers.list.load(Relaxed)));
                }
            } else {
                self.partial = true;
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Batch {
    number: u64,
    frame: u64,
    at_ms: u64,
    queue: usize,
    first: u64,
    last: u64,
    ordered: u64,
    waited: Option<u64>,
    calls_through: Option<u64>,
    lists: usize,
    native_compute: usize,
    memory_mib: Option<[u64; 2]>,
    holdings: Holdings,
}

impl Batch {
    fn calls_confirmed(&self, ran: u64) -> bool {
        self.calls_through.is_none_or(|end| ran >= end)
    }

    fn complete(&self, done: [u64; 2]) -> bool {
        let dependency = self.ordered.max(self.waited.unwrap_or_default());
        done[self.queue] >= self.last && done[other(self.queue)] >= dependency
    }
}

#[derive(Default, Clone, Copy)]
struct History {
    rows: [Option<Batch>; CAPACITY],
    next: usize,
    full: u64,
    event: Option<Event>,
}

impl History {
    fn push(&mut self, batch: Batch, done: [u64; 2]) {
        if self.rows[self.next].is_some_and(|old| !old.complete(done)) {
            self.full += 1;
            return;
        }
        self.rows[self.next] = Some(batch);
        self.next = (self.next + 1) % CAPACITY;
    }

    fn ordered(&self) -> impl Iterator<Item = &Batch> {
        self.rows[self.next..]
            .iter()
            .chain(&self.rows[..self.next])
            .flatten()
    }

    fn clearing(&mut self, recording: u64, finished: u64) {
        for row in self.rows.iter_mut().flatten() {
            if row.holdings.recording == recording {
                row.holdings.cleared_at.get_or_insert(finished);
            }
        }
    }

    fn snapshot(&mut self, event: Event) -> Option<Self> {
        self.rows[0]?;
        let due = match event {
            Event::Stall => self.event.is_none(),
            Event::Resume => self.event == Some(Event::Stall),
            Event::Loss => self.event != Some(Event::Loss),
        };
        if !due {
            return None;
        }
        self.event = Some(event);
        Some(*self)
    }
}

#[derive(Default)]
pub(super) struct Recorder {
    history: Mutex<History>,
    completed: [AtomicU64; 2],
    missed: AtomicU64,
}

impl Recorder {
    pub(super) fn observe(&self, values: [u64; 2]) {
        for (last, value) in self.completed.iter().zip(values) {
            if value != u64::MAX {
                last.fetch_max(value, Relaxed);
            }
        }
    }

    fn done(&self) -> [u64; 2] {
        self.completed.each_ref().map(|value| value.load(Relaxed))
    }

    fn sample_fences(&self, host: &Host) {
        self.observe(
            host.fences
                .each_ref()
                .map(|f| unsafe { f.GetCompletedValue() }),
        );
    }

    pub(super) fn sent(
        &self,
        host: &Host,
        number: u64,
        queue: usize,
        runs: &[&HostList],
        lists: &[Option<ID3D12CommandList>],
        [first, last]: [u64; 2],
    ) {
        self.sample_fences(host);
        let mut holdings = Holdings::default();
        holdings.sample(runs);
        holdings.partial |= lists.len() > LIST_LIMIT;
        let batch = Batch {
            number,
            frame: crate::submission::frame::current(),
            at_ms: super::now_ms(),
            queue,
            first,
            last,
            ordered: host.ordered[queue].load(Relaxed),
            waited: host.waited.try_lock().ok().map(|values| values[queue]),
            calls_through: super::issue::lining().then(|| super::issue::call_counts().1),
            lists: runs.len(),
            native_compute: if host.compute_queue.is_some() {
                lists
                    .iter()
                    .take(LIST_LIMIT)
                    .flatten()
                    .filter(|list| unsafe { list.GetType() == D3D12_COMMAND_LIST_TYPE_COMPUTE })
                    .count()
            } else {
                0
            },
            memory_mib: card_budget::last_figures().map(|f| [f.used >> 20, f.budget >> 20]),
            holdings,
        };
        if let Ok(mut history) = self.history.try_lock() {
            history.push(batch, self.done());
        } else {
            self.missed.fetch_add(1, Relaxed);
        }
    }

    pub(super) fn clearing(&self, recording: u64) {
        if let Ok(mut history) = self.history.try_lock() {
            history.clearing(recording, super::finished());
        } else {
            self.missed.fetch_add(1, Relaxed);
        }
    }
}

pub(crate) fn report(event: Event) {
    let Some(trace) = active() else { return };
    let Ok(mut history) = trace.history.try_lock() else {
        trace.missed.fetch_add(1, Relaxed);
        return;
    };
    let snapshot = history.snapshot(event);
    drop(history);
    let Some(snapshot) = snapshot else { return };
    let (started, finished) = super::submissions();
    if event != Event::Loss
        && started > finished
        && let Some(host) = super::made()
    {
        trace.sample_fences(host);
    }
    let done = trace.done();
    let (ran, _) = super::issue::call_counts();
    let now = super::now_ms();
    tracing::warn!(
        target: "kelvaroq_gpu::host",
        "batch lifetime {event:?} started={started} finished={finished} observed={done:?} full={} missed={}",
        snapshot.full, trace.missed.load(Relaxed)
    );
    for b in snapshot.ordered() {
        let h = b.holdings;
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            "batch lifetime {event:?} n={} frame={} age_ms={} q={} first={} last={} \
             guest_other={} waited_other={:?} lined={} lists={} native_compute={} \
             used_budget_mib={:?} rt_r_w_sets={:?} primary={:?} irradiance={:?} \
             uploads={} kept={} held={} mirrors={} textures={} chunks={} \
             sample={} clear_finished={:?} partial={} calls_confirmed={}",
            b.number, b.frame, now.saturating_sub(b.at_ms), b.queue, b.first, b.last,
            b.ordered, b.waited, b.calls_through.is_some(), b.lists, b.native_compute,
            b.memory_mib, h.structures, h.primary, h.irradiance,
            h.uploads, h.kept, h.held, h.mirrors, h.textures, h.chunks,
            h.recording, h.cleared_at, h.partial, b.calls_confirmed(ran)
        );
    }
}
