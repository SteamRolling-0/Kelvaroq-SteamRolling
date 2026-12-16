// SPDX-License-Identifier: GPL-3.0-or-later

use super::run::{Phase, Run};
use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;

const MAX_STAGES: usize = 128;
const MAX_FENCES: usize = 4;
const FOLLOW: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Queue {
    Graphics,
    Present,
}

#[derive(Clone, Copy)]
pub(crate) enum Work {
    Land,
    Panel,
    Generation,
    Replacement,
    Capture,
}

const KINDS: usize = Work::Capture as usize + 1;

#[derive(Default)]
struct Returns {
    relayed: AtomicU64,
    confirmed: [AtomicU64; KINDS],
}

pub(crate) struct Ticket {
    returns: Arc<Returns>,
    kind: Work,
}

impl Ticket {
    pub(crate) fn relayed(&self) {
        self.returns.relayed.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn confirm(self) {
        self.record();
    }

    fn record(&self) {
        self.returns.confirmed[self.kind as usize].fetch_add(1, Ordering::Release);
    }

    pub(crate) fn copied(self, completed: u64, target: u64) {
        if reached(completed, target) {
            self.confirm();
        }
    }
}

fn reached(completed: u64, target: u64) -> bool {
    completed != u64::MAX && completed >= target
}

struct Receipt(Ticket);

impl Drop for Receipt {
    fn drop(&mut self) {
        self.0.record();
    }
}

type Source = Mutex<Option<Stage>>;
static ACTIVE: OnceLock<Source> = OnceLock::new();

fn issue(kind: Work) -> Option<Ticket> {
    let mut active = ACTIVE.get()?.lock().unwrap_or_else(|e| e.into_inner());
    Some(active.as_mut()?.issue(kind))
}

pub(crate) fn batch() -> Option<Ticket> {
    issue(Work::Land)
}

pub(super) fn capture() -> Option<Ticket> {
    issue(Work::Capture)
}

pub(crate) fn replacement() -> Option<Ticket> {
    issue(Work::Replacement)
}

pub(crate) fn texture_table(counts: impl FnOnce() -> (usize, usize)) -> Option<u64> {
    let source = ACTIVE.get()?;
    let (entries, capacity) = counts();
    if capacity <= crate::host::REUSE_CAP_BYTES / size_of::<usize>()
        || std::thread::current().name() != Some("kelvaroq-land")
    {
        return None;
    }
    let place = source
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()?
        .place;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    if sequence >= 8 {
        return None;
    }
    tracing::info!(sequence, entries, capacity, pass = place.pass, zone = place.zone,
        phase = ?place.phase, "benchmark stage: releasing texture table");
    Some(sequence)
}

pub(crate) fn retire<T: 'static>(kind: Work, object: T) {
    match issue(kind) {
        Some(ticket) => crate::host::retire((object, Receipt(ticket))),
        None => crate::host::retire(object),
    }
}

pub(crate) fn boxed<T: Any + Send>(kind: Work, object: T) -> Box<dyn Any + Send> {
    boxed_with(issue(kind), object)
}

fn boxed_with<T: Any + Send>(ticket: Option<Ticket>, object: T) -> Box<dyn Any + Send> {
    match ticket {
        Some(ticket) => Box::new((object, Receipt(ticket))),
        None => Box::new(object),
    }
}

pub(crate) fn signalled(queue: Queue, fence: &ID3D12Fence, value: u64) {
    if let Some(source) = ACTIVE.get()
        && let Some(stage) = source.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
    {
        stage.signal(queue, fence, value);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    pass: usize,
    zone: usize,
    phase: Phase,
}

#[derive(Clone)]
struct Stage {
    place: Place,
    issued: [u64; KINDS],
    returns: Arc<Returns>,
    fences: Vec<(Queue, ID3D12Fence, u64)>,
    overflow: bool,
}

impl Stage {
    fn new(place: Place) -> Self {
        Self {
            place,
            issued: [0; KINDS],
            returns: Arc::default(),
            fences: Vec::new(),
            overflow: false,
        }
    }

    fn issue(&mut self, kind: Work) -> Ticket {
        self.issued[kind as usize] += 1;
        Ticket {
            returns: self.returns.clone(),
            kind,
        }
    }

    fn signal(&mut self, queue: Queue, fence: &ID3D12Fence, value: u64) {
        if let Some((_, _, last)) = self.fences.iter_mut().find(|(_, f, _)| f == fence) {
            *last = (*last).max(value);
        } else if self.fences.len() < MAX_FENCES {
            self.fences.push((queue, fence.clone(), value));
        } else {
            self.overflow = true;
        }
    }

    fn sample(&self) -> Sample {
        let confirmed = self
            .returns
            .confirmed
            .each_ref()
            .map(|n| n.load(Ordering::Acquire));
        let fences = self
            .fences
            .iter()
            .map(|(queue, fence, target)| (*queue, unsafe { fence.GetCompletedValue() }, *target))
            .collect();
        Sample {
            confirmed,
            relayed: self.returns.relayed.load(Ordering::Relaxed),
            fences,
        }
    }

    fn drained(&self, sample: &Sample) -> bool {
        !self.overflow
            && sample
                .fences
                .iter()
                .all(|&(_, done, target)| reached(done, target))
            && sample.confirmed == self.issued
    }

    fn report(&self, event: &'static str, sample: &Sample) {
        tracing::info!(
            event,
            pass = self.place.pass,
            zone = self.place.zone,
            phase = ?self.place.phase,
            issued = ?self.issued,
            relayed = sample.relayed,
            confirmed = ?sample.confirmed,
            fences = ?sample.fences,
            overflow = self.overflow,
            "benchmark stage: land, panel, generation, replacement, capture"
        );
    }
}

struct Sample {
    confirmed: [u64; KINDS],
    relayed: u64,
    fences: Vec<(Queue, u64, u64)>,
}

pub(super) struct Watch<'a> {
    source: &'a Source,
    current: Option<Place>,
    opened: usize,
    pending: Vec<(Instant, Stage)>,
    pulse: Instant,
    samples: u8,
}

impl<'a> Watch<'a> {
    pub(super) fn start(run: &Run) -> Option<Watch<'static>> {
        let value = std::env::var("KELVAROQ_BENCH_STAGE_DRAIN").ok();
        Watch::start_if(&ACTIVE, run, value.as_deref())
    }

    fn start_if(source: &'a OnceLock<Source>, run: &Run, value: Option<&str>) -> Option<Self> {
        (value == Some("1")).then(|| Self::new(source.get_or_init(|| Mutex::new(None)), run))
    }

    fn new(source: &'a Source, run: &Run) -> Self {
        let mut watch = Self {
            source,
            current: None,
            opened: 0,
            pending: Vec::new(),
            pulse: Instant::now(),
            samples: 0,
        };
        watch.transition(run);
        watch
    }

    pub(super) fn transition(&mut self, run: &Run) {
        if self.opened != 0 && self.current.is_none() {
            return;
        }
        let place = Place {
            pass: run.pass,
            zone: run.zone,
            phase: run.phase,
        };
        if self.current == Some(place) {
            return;
        }
        if run.phase == Phase::Done || self.opened == MAX_STAGES {
            self.stop();
            return;
        }
        self.rotate(Some(place));
        self.opened += 1;
        self.samples = 0;
        self.pulse = Instant::now();
        tracing::info!(
            pass = place.pass,
            zone = place.zone,
            phase = ?place.phase,
            "benchmark stage: open"
        );
    }

    fn rotate(&mut self, next: Option<Place>) {
        let old = std::mem::replace(
            &mut *self.source.lock().unwrap_or_else(|e| e.into_inner()),
            next.map(Stage::new),
        );
        self.current = next;
        if let Some(stage) = old {
            let sample = stage.sample();
            if stage.drained(&sample) {
                stage.report("drained", &sample);
            } else {
                stage.report("pending", &sample);
                self.pending.push((Instant::now(), stage));
            }
        }
    }

    pub(super) fn stop(&mut self) {
        if self.current.is_some() {
            self.rotate(None);
        }
    }

    pub(super) fn poll(&mut self) {
        self.pending.retain(|(at, stage)| {
            let sample = stage.sample();
            if stage.drained(&sample) {
                stage.report("drained", &sample);
            } else if at.elapsed() >= FOLLOW {
                stage.report("unconfirmed", &sample);
            } else {
                return true;
            }
            false
        });

        if self.current.is_some_and(|p| p.phase == Phase::Warmup)
            && self.samples < 5
            && self.pulse.elapsed() >= Duration::from_secs(1)
        {
            self.samples += 1;
            self.pulse = Instant::now();
            let stage = self
                .source
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(stage) = stage {
                stage.report("open", &stage.sample());
            }
        }
    }
}

impl Drop for Watch<'_> {
    fn drop(&mut self) {
        self.stop();
        for (_, stage) in &self.pending {
            let sample = stage.sample();
            let event = if stage.drained(&sample) {
                "drained"
            } else {
                "unconfirmed"
            };
            stage.report(event, &sample);
        }
    }
}

#[cfg(test)]
pub(crate) fn cost_stage() -> Option<impl Drop> {
    Watch::start(&Run::new(Vec::new(), None))
}
