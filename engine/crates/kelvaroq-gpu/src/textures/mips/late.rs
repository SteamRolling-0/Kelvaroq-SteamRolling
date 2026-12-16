use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use super::timing::{self, Key};
use super::{Hold, Name, Record};
use crate::memory::{card_budget::pressure, commit::margin};

mod reads;
pub(super) use reads::Read;
use reads::Reads;

static WINDOW: OnceLock<Mutex<Window>> = OnceLock::new();
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) fn configure() -> bool {
    let on = timing::wanted(std::env::var("KELVAROQ_STREAM_LATE_DIAG").ok().as_deref());
    if on {
        WINDOW.get_or_init(|| Mutex::new(Window::new()));
    }
    on
}

pub fn init_stream_diagnostics() {
    let verbose = timing::enabled();
    tracing::info!(
        "stream diagnostics: KELVAROQ_STREAM_LATE_DIAG={} KELVAROQ_MIP_TIMING={}",
        u8::from(stream_diagnostics_enabled()),
        u8::from(verbose)
    );
}

pub fn stream_diagnostics_enabled() -> bool {
    WINDOW.get().is_some()
}

pub(super) fn active() -> bool {
    ACTIVE.load(Relaxed)
}

fn with_window<T>(f: impl FnOnce(&mut Window) -> T) -> Option<T> {
    let mut w = WINDOW.get()?.lock().unwrap_or_else(|e| e.into_inner());
    let active = w.live != 0;
    let out = f(&mut w);
    if active != (w.live != 0) {
        ACTIVE.store(w.live != 0, Relaxed);
    }
    Some(out)
}

#[derive(Default, Debug)]
struct Counts {
    requests: u64,
    changes: u64,
    hits: u64,
    pressed: u64,
    evictions: u64,
    trim_evictions: u64,
    pressed_evictions: u64,
    give_way_evictions: u64,
    shedding_evictions: u64,
    reasks: u64,
    rereads: u64,
    cancelled: u64,
    failed: u64,
    released: u64,
    superseded: u64,
    lost_changes: u64,
    lost_evictions: u64,
    lost_reads: u64,
}

#[derive(Default, Debug)]
struct Visible {
    count: u64,
    changes: u64,
    pressed: u64,
    hits: u64,
    reads: u64,
    rereads: u64,
    after_give_way: u64,
    after_trim: u64,
    lower_running: u64,
}

#[derive(Default, Debug)]
struct PeakUs {
    request_to_read: u64,
    read_to_end: u64,
    queue: u64,
    queue_with_lower: u64,
    queue_without_lower: u64,
    end_to_resident: u64,
    resident_to_draw: u64,
    draw_to_present: u64,
    total: u64,
    reread_total: u64,
    eviction_to_request: u64,
}

#[derive(Default)]
struct Report {
    counts: Counts,
    visible: Visible,
    peak: PeakUs,
}

#[derive(Clone, Copy, Default)]
struct Pressure {
    pressed: bool,
    give_way: bool,
    shedding: bool,
}

impl Pressure {
    fn sample() -> Self {
        Self {
            pressed: margin::pressed(),
            give_way: margin::kept_give_way(),
            shedding: pressure::shedding(),
        }
    }
}

#[derive(Clone, Copy)]
struct Eviction {
    name: Name,
    desc: [u32; 14],
    previous: Previous,
}

#[derive(Clone, Copy)]
struct Previous {
    at: u64,
    give_way: bool,
    from_trim: bool,
}

#[derive(Clone, Copy)]
struct Sample {
    key: Key,
    first: u32,
    hit: bool,
    pressed: bool,
    requested: u64,
    previous: Option<Previous>,
    begin: Option<u64>,
    end: Option<u64>,
    queue: [Option<u64>; 2],
    resident: Option<(usize, u64)>,
    drawn: Option<u64>,
}

impl Sample {
    fn reread(&self) -> bool {
        self.previous.is_some() && self.begin.is_some() && self.end.is_some()
    }

    fn present(self, report: &mut Report, at: u64) {
        let (Some((_, resident)), Some(drawn)) = (self.resident, self.drawn) else {
            return;
        };
        let v = &mut report.visible;
        let p = &mut report.peak;
        v.count += 1;
        v.changes += u64::from(self.key.change != 0);
        v.pressed += u64::from(self.pressed);
        v.hits += u64::from(self.hit);
        v.lower_running += u64::from(self.queue[1].is_some());
        let total = at.saturating_sub(self.requested);
        p.total = p.total.max(total);
        p.resident_to_draw = p.resident_to_draw.max(drawn.saturating_sub(resident));
        p.draw_to_present = p.draw_to_present.max(at.saturating_sub(drawn));
        let Some(end) = self.end else { return };
        p.end_to_resident = p.end_to_resident.max(resident.saturating_sub(end));
        let Some(begin) = self.begin else { return };
        v.reads += 1;
        p.request_to_read = p.request_to_read.max(begin.saturating_sub(self.requested));
        p.read_to_end = p.read_to_end.max(end.saturating_sub(begin));
        p.queue_without_lower = p.queue_without_lower.max(self.queue[0].unwrap_or(0));
        p.queue_with_lower = p.queue_with_lower.max(self.queue[1].unwrap_or(0));
        p.queue = p.queue_without_lower.max(p.queue_with_lower);
        if let Some(previous) = self.previous {
            v.rereads += 1;
            v.after_give_way += u64::from(previous.give_way);
            v.after_trim += u64::from(previous.from_trim);
            p.reread_total = p.reread_total.max(total);
            p.eviction_to_request = p
                .eviction_to_request
                .max(self.requested.saturating_sub(previous.at));
        }
    }
}

const BUCKETS: usize = 4096;
const WAYS: usize = 4;
const HISTORY: usize = 8192;
type Bucket = [Option<Sample>; WAYS];

fn bucket(handle: u64) -> usize {
    handle as usize % BUCKETS
}

fn history(name: Name) -> usize {
    let mut hash = DefaultHasher::new();
    name.hash(&mut hash);
    hash.finish() as usize % HISTORY
}

fn find(slots: &mut [Bucket], key: Key) -> Option<&mut Option<Sample>> {
    slots[bucket(key.handle)]
        .iter_mut()
        .find(|slot| slot.as_ref().is_some_and(|s| s.key == key))
}

struct Window {
    slots: Vec<Bucket>,
    live: usize,
    draws: Vec<(u64, Key)>,
    evictions: Vec<Option<Eviction>>,
    reads: Reads,
    report: Report,
}

impl Window {
    fn new() -> Self {
        Self {
            slots: vec![[None; WAYS]; BUCKETS],
            live: 0,
            draws: Vec::with_capacity(BUCKETS * WAYS),
            evictions: vec![None; HISTORY],
            reads: Reads::new(),
            report: Report::default(),
        }
    }

    fn evict(&mut self, name: Name, desc: [u32; 14], pressure: Pressure, from_trim: bool, at: u64) {
        let c = &mut self.report.counts;
        c.evictions += 1;
        c.trim_evictions += u64::from(from_trim);
        c.pressed_evictions += u64::from(pressure.pressed);
        c.give_way_evictions += u64::from(pressure.give_way);
        c.shedding_evictions += u64::from(pressure.shedding);
        let old = self.evictions[history(name)].replace(Eviction {
            name,
            desc,
            previous: Previous {
                at,
                give_way: pressure.give_way,
                from_trim,
            },
        });
        c.lost_evictions += u64::from(old.is_some());
    }

    fn take_eviction(&mut self, name: Name) -> Option<Eviction> {
        self.evictions[history(name)].take_if(|e| e.name == name)
    }

    fn request(
        &mut self,
        key: Key,
        first: u32,
        content: Option<(Name, &[u32; 14])>,
        hit: bool,
        pressed: bool,
        at: u64,
    ) {
        let previous = content.and_then(|(name, desc)| {
            self.take_eviction(name)
                .filter(|e| !hit && e.desc == *desc)
                .map(|e| e.previous)
        });
        let c = &mut self.report.counts;
        c.requests += 1;
        c.changes += u64::from(key.change != 0);
        c.hits += u64::from(hit);
        c.pressed += u64::from(pressed);
        c.reasks += u64::from(previous.is_some());
        let slots = &mut self.slots[bucket(key.handle)];
        let slot = slots
            .iter_mut()
            .min_by_key(|s| s.as_ref().map(|s| s.requested))
            .unwrap();
        if slot.is_some() {
            c.lost_changes += 1;
        } else {
            self.live += 1;
        }
        *slot = Some(Sample {
            key,
            first,
            hit,
            pressed,
            requested: at,
            previous,
            begin: None,
            end: None,
            queue: [None; 2],
            resident: None,
            drawn: None,
        });
    }

    fn sample(&mut self, key: Key) -> Option<&mut Sample> {
        find(&mut self.slots, key)?.as_mut()
    }

    fn begin(&mut self, key: Key, at: u64) {
        if let Some(s) = self.sample(key) {
            s.begin.get_or_insert(at);
            s.end = None;
        }
    }

    fn end(&mut self, key: Key, at: u64) {
        if let Some(s) = self.sample(key) {
            s.end = Some(at);
        }
    }

    fn resident(&mut self, key: Key, object: usize, at: u64) {
        let Some(s) = self.sample(key) else { return };
        if s.resident.is_some() {
            return;
        }
        s.resident = Some((object, at));
        let reread = s.reread();
        self.report.counts.rereads += u64::from(reread);
        for slot in &mut self.slots[bucket(key.handle)] {
            if slot.as_ref().is_some_and(|s| {
                s.key.handle == key.handle
                    && s.key.change < key.change
                    && s.drawn.is_none()
                    && s.resident.is_some_and(|(id, _)| id == object)
            }) {
                *slot = None;
                self.live -= 1;
                self.report.counts.superseded += 1;
            }
        }
    }

    fn draw(&mut self, handle: u64, first: u32, object: usize, frame: u64, at: u64) {
        let Some(s) = self.slots[bucket(handle)]
            .iter_mut()
            .flatten()
            .filter(|s| {
                s.key.handle == handle
                    && s.first == first
                    && s.resident.is_some_and(|(id, _)| id == object)
            })
            .max_by_key(|s| s.key.change)
        else {
            return;
        };
        if s.drawn.is_some() {
            return;
        }
        if self.draws.len() == BUCKETS * WAYS {
            self.report.counts.lost_changes += 1;
            return;
        }
        s.drawn = Some(at);
        self.draws.push((frame, s.key));
    }

    fn present(&mut self, frame: u64, at: u64) {
        self.draws.retain(|&(draw, key)| {
            if draw > frame {
                return true;
            }
            if let Some(slot) = find(&mut self.slots, key)
                && let Some(s) = slot.take()
            {
                self.live -= 1;
                s.present(&mut self.report, at);
            }
            false
        });
    }

    fn discard(&mut self, key: Key) {
        if let Some(slot) = find(&mut self.slots, key) {
            *slot = None;
            self.live -= 1;
        }
    }

    fn release(&mut self, handle: u64) {
        for slot in &mut self.slots[bucket(handle)] {
            if slot.as_ref().is_some_and(|s| s.key.handle == handle) {
                *slot = None;
                self.live -= 1;
                self.report.counts.released += 1;
            }
        }
    }
}

pub(super) fn requested(handle: u64, r: &Record) {
    with_window(|w| {
        if let Some(c) = r.changes.back() {
            w.request(
                Key {
                    handle,
                    change: c.id,
                },
                c.first,
                c.name.map(|n| (n, &r.key)),
                c.found,
                margin::pressed(),
                timing::now(),
            );
        }
    });
}

pub(super) fn entered(name: Name) {
    with_window(|w| {
        w.take_eviction(name);
    });
}

pub(super) fn evicted(name: Name, desc: &[u32; 14], from_trim: bool) {
    with_window(|w| w.evict(name, *desc, Pressure::sample(), from_trim, timing::now()));
}

pub(super) fn read_begin(key: Key, at: u64) {
    with_window(|w| w.begin(key, at));
}

pub(super) fn read_end(key: Key, at: u64) {
    with_window(|w| w.end(key, at));
}

pub(super) fn failed(handle: u64, change: u64) {
    with_window(|w| {
        w.report.counts.failed += 1;
        w.discard(Key { handle, change });
    });
}

pub(super) fn resident(key: Key, object: usize) {
    with_window(|w| w.resident(key, object, timing::now()));
}

pub(super) fn drawn(handle: u64, first: u32, object: usize, frame: u64, at: u64) {
    with_window(|w| w.draw(handle, first, object, frame, at));
}

pub(super) fn presented(frame: u64, at: u64) {
    with_window(|w| w.present(frame, at));
}

pub(super) fn released(handle: u64) {
    with_window(|w| w.release(handle));
}

pub(super) fn report() {
    if let Some((report, pending, queued)) =
        with_window(|w| (std::mem::take(&mut w.report), w.live, w.reads.live))
    {
        tracing::info!(
            "stream late: {:?} {:?} {:?} pending={pending} queued={queued}",
            report.counts,
            report.visible,
            report.peak,
        );
    }
}
