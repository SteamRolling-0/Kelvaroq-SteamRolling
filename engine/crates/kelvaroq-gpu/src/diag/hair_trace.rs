// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use crate::device::object::This;
use crate::host::HostList;
use crate::memory::alias_pool::rules::Touch;
use crate::submission::descriptor::{View, host::TextureSide};
use crate::submission::{frame, queue};

const MASK: &str = "0a5ecfee6b79e13b";
const CLASSIFY: &str = "bfad8c6743ac5977";
const COMMANDS: u64 = 256;
const VIEWS: usize = 24;
const SUBMISSIONS: u64 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Immediate,
    Measured,
}

impl Mode {
    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("1") => Self::Immediate,
            Some("menu") => Self::Measured,
            _ => Self::Off,
        }
    }

    fn accepts(self, measuring: bool) -> bool {
        self == Self::Immediate || (self == Self::Measured && measuring)
    }
}

static TRACE: OnceLock<Option<Trace>> = OnceLock::new();

pub(super) fn start() {
    TRACE.get_or_init(|| {
        let mode = Mode::parse(std::env::var("KELVAROQ_HAIR_TRACE").ok().as_deref());
        tracing::info!(?mode, "hair trace (KELVAROQ_HAIR_TRACE)");
        Trace::new(mode)
    });
}

fn trace() -> Option<&'static Trace> {
    TRACE.get().and_then(Option::as_ref)
}

struct Trace {
    mode: Mode,
    generations: AtomicU64,
    commands: AtomicU64,
    finished: AtomicU64,
    submissions: AtomicU64,
}

fn claim(counter: &AtomicU64, limit: u64) -> Option<u64> {
    counter
        .fetch_update(Relaxed, Relaxed, |n| (n < limit).then_some(n + 1))
        .ok()
        .map(|n| n + 1)
}

impl Trace {
    fn new(mode: Mode) -> Option<Self> {
        (mode != Mode::Off).then(|| Self {
            mode,
            generations: AtomicU64::new(0),
            commands: AtomicU64::new(0),
            finished: AtomicU64::new(0),
            submissions: AtomicU64::new(0),
        })
    }

    fn texture(&self, presented: u64) -> Texture {
        let generation = self.generations.fetch_add(1, Relaxed) + 1;
        Texture {
            generation,
            created_after: presented,
            write_list: AtomicU64::new(0),
        }
    }

    fn select(&self, hash: &str, measuring: bool) -> Option<(u64, &'static str)> {
        if !self.mode.accepts(measuring) {
            return None;
        }
        let pass = match hash {
            MASK => "HairOnly",
            CLASSIFY => "HairTileClassify",
            _ => return None,
        };
        Some((claim(&self.commands, COMMANDS)?, pass))
    }
}

pub(crate) struct Texture {
    generation: u64,
    created_after: u64,
    write_list: AtomicU64,
}

pub(crate) fn created() -> Option<Box<Texture>> {
    trace()
        .filter(|trace| trace.finished.load(Relaxed) < COMMANDS)
        .map(|trace| Box::new(trace.texture(queue::presented())))
}

impl Texture {
    pub(crate) fn write_use(&self, list: u64) {
        self.write_list.store(list, Relaxed);
    }

    fn snapshot(&self, first: Touch, fed: bool, shared: bool) -> Snapshot {
        Snapshot {
            generation: self.generation,
            created_after: self.created_after,
            write_list: self.write_list.load(Relaxed),
            first,
            fed,
            shared,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Snapshot {
    generation: u64,
    created_after: u64,
    write_list: u64,
    first: Touch,
    fed: bool,
    shared: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Srv,
    Uav,
}

struct Resolution {
    access: Access,
    copy: Option<Snapshot>,
    alias: bool,
    twin: bool,
}

impl fmt::Debug for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.access)?;
        let Some(copy) = self.copy else {
            return f.write_str("(no tracked copy)");
        };
        write!(
            f,
            "(gen={} created_after={} first={:?} fed={} shared={} previous_write_list={} alias={} twin={})",
            copy.generation,
            copy.created_after,
            copy.first,
            copy.fed,
            copy.shared,
            copy.write_list,
            self.alias,
            self.twin
        )
    }
}

#[derive(Default)]
struct Bindings {
    resolved: Vec<Resolution>,
    omitted: usize,
}

impl Bindings {
    fn push(&mut self, resolution: Resolution) {
        if self.resolved.len() < VIEWS {
            self.resolved.push(resolution);
        } else {
            self.omitted += 1;
        }
    }
}

#[derive(Default)]
pub(crate) struct ListTrace {
    binding: AtomicBool,
    recorded: AtomicBool,
    bindings: Mutex<Bindings>,
}

impl ListTrace {
    pub(crate) fn reset(&self) {
        self.recorded.store(false, Relaxed);
    }

    fn capture(&self, bind: impl FnOnce() -> bool) -> bool {
        self.binding.store(true, Relaxed);
        let bound = bind();
        self.binding.store(false, Relaxed);
        bound
    }

    #[inline]
    pub(crate) fn view(&self, view: &View, side: &TextureSide) {
        if !self.binding.load(Relaxed) {
            return;
        }
        self.resolved(view, side);
    }

    #[cold]
    fn resolved(&self, view: &View, side: &TextureSide) {
        let (access, desc) = match view {
            View::Shader(0, _) | View::Unordered(0, ..) => return,
            View::Shader(_, desc) => (Access::Srv, desc),
            View::Unordered(_, _, desc) => (Access::Uav, desc),
            _ => return,
        };
        let texture = desc.as_ref().is_some_and(|words| match access {
            Access::Srv => (2..=10).contains(&words[1]),
            Access::Uav => matches!(words[1], 2..=5 | 8),
        });
        if side.copy.is_none() && !texture {
            return;
        }
        let copy = side.copy.as_ref().and_then(|host| {
            let texture = host.hair_trace.as_ref()?;
            Some(texture.snapshot(host.touch(), host.fed(), host.shared()))
        });
        let resolution = Resolution {
            access,
            copy,
            alias: side.alias.is_some(),
            twin: side.twin.is_some(),
        };
        self.bindings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(resolution);
    }

    fn finish(&self, outcome: Outcome) -> Bindings {
        self.binding.store(false, Relaxed);
        if outcome == Outcome::Recorded {
            self.recorded.store(true, Relaxed);
        }
        std::mem::take(&mut *self.bindings.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn submission(&self, trace: &Trace) -> Option<u64> {
        if !self.recorded.load(Relaxed) {
            return None;
        }
        claim(&trace.submissions, SUBMISSIONS)
    }

    pub(crate) fn submitted(&self, list: &HostList, queue: usize, batch: u64, index: usize) {
        let Some(order) = trace().and_then(|trace| self.submission(trace)) else {
            return;
        };
        let (ticks, hz) = super::session::clock();
        tracing::info!(
            order,
            batch,
            index,
            queue,
            list = list.id(),
            after_present = queue::presented(),
            qpc_ticks = ticks,
            qpc_hz = hz,
            "hair trace: submission"
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Call {
    Threads,
    Groups,
    Indirect,
}

fn requested_tile([x, y, z]: [u32; 3], group: [u32; 3]) -> Option<u64> {
    if group != [8, 8, 1] || x == 0 || y == 0 || z == 0 {
        return None;
    }
    let columns = (x - 1) % 8 + 1;
    let rows = (y - 1) % 8 + 1;
    let row = (1u64 << columns) - 1;
    Some((0..rows).fold(0, |mask, y| mask | (row << (8 * y))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    NotIssued,
    NoPipeline,
    BindFailed,
    Recorded,
}

struct Command<'a> {
    trace: &'a Trace,
    watch: &'a ListTrace,
    number: u64,
    list: u64,
    frame: u64,
    after_present: u64,
    pass: &'static str,
    available: bool,
    call: Call,
    counts: [u32; 3],
    requested_tile: Option<u64>,
    outcome: Outcome,
}

#[derive(Default)]
pub(crate) struct Dispatch<'a>(Option<Box<Command<'a>>>);

impl<'a> Dispatch<'a> {
    pub(crate) fn begin(list: &'a HostList, pipeline: This, call: Call, counts: [u32; 3]) -> Self {
        let Some(trace) = trace() else {
            return Self::default();
        };
        if trace.commands.load(Relaxed) >= COMMANDS {
            return Self::default();
        }
        let Some((number, pass)) = crate::pipeline::program_hashes(pipeline)
            .next()
            .and_then(|hash| trace.select(hash, super::session::measuring()))
        else {
            return Self::default();
        };
        Self(Some(Box::new(Command {
            trace,
            watch: &list.hair_trace,
            number,
            list: list.id(),
            frame: frame::current(),
            after_present: queue::presented(),
            pass,
            available: crate::pipeline::available(pipeline),
            call,
            counts,
            requested_tile: None,
            outcome: Outcome::NotIssued,
        })))
    }

    pub(crate) fn no_pipeline(&mut self) {
        if let Some(command) = &mut self.0 {
            command.outcome = Outcome::NoPipeline;
        }
    }

    pub(crate) fn bind(&mut self, bind: impl FnOnce() -> bool) -> bool {
        let Some(command) = &mut self.0 else {
            return bind();
        };
        let bound = command.watch.capture(bind);
        if !bound {
            command.outcome = Outcome::BindFailed;
        }
        bound
    }

    pub(crate) fn thread_group(&mut self, group: [u32; 3]) {
        if let Some(command) = &mut self.0 {
            command.requested_tile = requested_tile(command.counts, group);
        }
    }

    pub(crate) fn recorded(&mut self) {
        if let Some(command) = &mut self.0 {
            command.outcome = Outcome::Recorded;
        }
    }
}

impl Drop for Dispatch<'_> {
    fn drop(&mut self) {
        let Some(c) = &self.0 else { return };
        let bindings = c.watch.finish(c.outcome);
        c.trace.finished.fetch_add(1, Relaxed);
        tracing::info!(
            command = c.number, list = c.list, frame = c.frame, after_present = c.after_present,
            pass = c.pass, available_at_entry = c.available, call = ?c.call, counts = ?c.counts,
            requested_tile = ?c.requested_tile,
            outcome = ?c.outcome, resolutions = ?bindings.resolved, omitted = bindings.omitted,
            "hair trace: dispatch"
        );
    }
}
