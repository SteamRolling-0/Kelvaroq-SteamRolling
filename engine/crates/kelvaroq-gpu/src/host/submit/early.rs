// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use crate::host::behind_flights::{join_ranges, touches};
use crate::host::deferred::{IndexedViews, Step};
use crate::host::vendor_profile::{self, Lever, Setting};
use crate::host::{FastSet, HostList};

pub(in crate::host) const PAGE: usize = 64 << 10;

pub(in crate::host) const LEAST: u64 = 256;

const TRIES: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::host) enum Mode {
    Off,
    Plan,
    Live,
}

fn asked(value: Option<&str>) -> Option<Mode> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" => Some(Mode::Off),
        "plan" => Some(Mode::Plan),
        "1" | "on" => Some(Mode::Live),
        _ => None,
    }
}

pub(in crate::host) fn by_card(vendor: u32) -> Mode {
    if one_batch_card(vendor) { Mode::Off } else { Mode::Live }
}

fn one_batch_card(vendor: u32) -> bool {
    vendor_profile::default_for(Lever::SendEarly, vendor) == Setting::Off
}

pub(in crate::host) fn mode_of(value: Option<&str>, vendor: u32) -> Mode {
    asked(value).unwrap_or_else(|| by_card(vendor))
}

#[cfg(test)]
pub(in crate::host) static CARD_FOR_TESTS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

fn card() -> Option<u32> {
    let vendor = crate::host::made_profile_vendor()?;
    #[cfg(test)]
    let vendor = match CARD_FOR_TESTS.load(Relaxed) {
        0 => vendor,
        other => other,
    };
    Some(vendor)
}

pub(in crate::host) fn mode() -> Mode {
    if crate::host::arc::inline_batches() {
        return Mode::Off;
    }
    static MODE: OnceLock<Mode> = OnceLock::new();
    if let Some(&mode) = MODE.get() {
        return mode;
    }
    let value = std::env::var("KELVAROQ_SEND_EARLY").ok();
    let Some(vendor) = card() else {
        return mode_of(value.as_deref(), 0);
    };
    *MODE.get_or_init(|| {
        let mode = mode_of(value.as_deref(), vendor);
        FIRST_FRAME.store(crate::submission::frame::current(), Relaxed);
        tracing::info!(
            target: "kelvaroq_gpu::host",
            mode = name(mode),
            groups = groups(),
            least = LEAST,
            vendor = %format!("{vendor:#06x}"),
            "send early: {} ({})",
            match mode {
                Mode::Off => "off, every call goes as one batch",
                Mode::Plan => "cuts planned and counted, every call still goes as one batch",
                Mode::Live => "a call's lists go to the queue in groups closed against each other, each once prepared",
            },
            why(asked(value.as_deref()).is_some(), vendor)
        );
        mode
    })
}

fn why(asked: bool, vendor: u32) -> &'static str {
    match (asked, one_batch_card(vendor)) {
        (true, _) => "KELVAROQ_SEND_EARLY set",
        (false, true) => "auto: off on every card, KELVAROQ_SEND_EARLY=1 sends in groups",
        (false, false) => "auto: on, KELVAROQ_SEND_EARLY=0 sends each call as one batch",
    }
}

fn name(mode: Mode) -> &'static str {
    match mode {
        Mode::Off => "0",
        Mode::Plan => "plan",
        Mode::Live => "1",
    }
}

fn protect_indexed_views(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn keep_heap_prologue() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("KELVAROQ_CHAR_DARK_FIX").ok();
        let on = protect_indexed_views(value.as_deref());
        tracing::info!(
            on,
            "send early: keep indexed reads with their heap refreshes"
        );
        on
    })
}

pub(in crate::host) fn groups() -> usize {
    static GROUPS: OnceLock<usize> = OnceLock::new();
    *GROUPS.get_or_init(|| groups_of(std::env::var("KELVAROQ_SEND_EARLY_GROUPS").ok().as_deref()))
}

pub(in crate::host) fn groups_of(value: Option<&str>) -> usize {
    value
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(3usize)
        .clamp(2, 3)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::host) enum Kind {
    Refresh,
    Fill,
    Copy,
    Host,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::host) enum Why {
    Twice,
    Run,
    Setup,
    Open,
    Read(Kind),
    Shaders,
    Ahead,
    HeapRefresh,
}

#[derive(Default, Clone, Debug)]
pub(in crate::host) struct Lot {
    pub(in crate::host) weight: u64,
    pub(in crate::host) run: bool,
    pub(in crate::host) setup: bool,
    pub(in crate::host) open: bool,
    pub(in crate::host) reads: Vec<(usize, usize, Kind)>,
    pub(in crate::host) writes: Vec<(usize, usize)>,
    pub(in crate::host) shaders: Vec<(usize, usize)>,
    pub(in crate::host) ahead: Vec<(usize, usize)>,
    pub(in crate::host) held: Vec<(usize, usize)>,
    indexed: Vec<IndexedViews>,
}

pub(in crate::host) fn weight(h: &HostList) -> u64 {
    let d = h.deferred();
    d.copies
        .iter()
        .fold(1 + d.copies.len() as u64, |w, step| match step {
            &Step::Copy(_, _, len, _) | &Step::Fill(_, _, len, _) => w + (len >> 16) as u64,
            _ => w,
        })
}

pub(in crate::host) fn lot(
    hosts: &[&HostList],
    line: (&[(usize, usize)], &[(usize, usize, usize)]),
) -> Lot {
    let (written, by_copy) = line;
    let mut lot = Lot::default();
    let keep_heap = keep_heap_prologue();
    for h in hosts {
        lot.weight += weight(h);
        lot.setup |= h.repeat().syncs;
        let objects = h.readback_writes();
        let d = h.deferred();
        if keep_heap && let Some(views) = d.indexed {
            lot.indexed.push(views);
        }
        lot.open |= !d.open_uses.is_empty();
        lot.held.extend(d.copies_held.values().map(|copy| {
            let (start, len) = copy.span();
            (start as usize, (start + len) as usize)
        }));
        for step in &d.copies {
            match step {
                &Step::Copy(dst, src, len, _) => {
                    lot.reads.push((src, src + len, Kind::Copy));
                    lot.writes.push((dst, dst + len));
                    lot.ahead.push((dst, dst + len));
                }
                &Step::Fill(_, src, len, _) => lot.reads.push((src, src + len, Kind::Fill)),
                &Step::HostRead(src, len, _) => lot.reads.push((src, src + len, Kind::Host)),
                Step::Refresh(copy, address, len, _) | Step::Exact(copy, address, len, _) => {
                    let (from, to) = (*address, *address + *len);
                    lot.reads.push((from, to, Kind::Refresh));
                    let mine = std::sync::Arc::as_ptr(copy) as usize;
                    if matches!(step, Step::Refresh(..))
                        && touches(written, from, to)
                        && by_copy
                            .iter()
                            .any(|&(o, a, b)| o != mine && a < to && from < b)
                    {
                        lot.writes.push((from, to));
                        lot.ahead.push((from, to));
                    }
                }
                Step::GpuWrite(_, address, len) => {
                    lot.writes.push((*address, *address + *len));
                    lot.shaders.push((*address, *address + *len));
                }
                Step::Run(_) => lot.run = true,
                Step::Host(_) => {}
            }
        }
        lot.writes.extend(
            d.writes
                .iter()
                .map(|&(at, _, bytes)| (at, at.saturating_add(bytes))),
        );
        lot.writes.extend(
            d.backs
                .iter()
                .filter_map(crate::host::read_back_ring::Rows::title_range),
        );
        drop(d);
        for (_, ranges) in &objects {
            lot.writes.extend_from_slice(ranges.as_slice());
        }
        lot.held.extend(
            h.card_reads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .map(|&(_, from, to)| (from, to)),
        );
    }
    lot
}

fn pages(from: usize, to: usize) -> (usize, usize) {
    (
        from & !(PAGE - 1),
        to.saturating_add(PAGE - 1) & !(PAGE - 1),
    )
}

#[derive(Default)]
pub(in crate::host) struct Prefix {
    written: Vec<(usize, usize)>,
    touched: Vec<(usize, usize)>,
    heap_readers: FastSet<u64>,
}

impl Prefix {
    pub(in crate::host) fn take(&mut self, lots: &[Lot]) {
        for views in lots.iter().flat_map(|lot| &lot.indexed) {
            if let IndexedViews::Reader(table) = views {
                self.heap_readers.insert(*table);
            }
        }
        join_ranges(
            &mut self.written,
            lots.iter()
                .flat_map(|l| l.writes.iter().map(|&(a, b)| pages(a, b))),
        );
        join_ranges(
            &mut self.touched,
            lots.iter().flat_map(|l| {
                l.writes
                    .iter()
                    .chain(&l.held)
                    .copied()
                    .chain(l.reads.iter().map(|&(a, b, _)| (a, b)))
                    .map(|(a, b)| pages(a, b))
            }),
        );
    }
}

pub(in crate::host) fn refusal(prefix: &Prefix, rest: &[Lot]) -> Option<Why> {
    if rest.iter().any(|l| l.run) {
        return Some(Why::Run);
    }
    if rest.iter().any(|l| l.setup) {
        return Some(Why::Setup);
    }
    if rest.iter().any(|l| l.open) {
        return Some(Why::Open);
    }
    for l in rest {
        if l.indexed.iter().any(|views| {
            matches!(views, IndexedViews::Refresh(table) if prefix.heap_readers.contains(table))
        }) {
            return Some(Why::HeapRefresh);
        }
        if let Some(&(_, _, kind)) = l
            .reads
            .iter()
            .find(|&&(a, b, _)| touches(&prefix.written, a, b))
        {
            return Some(Why::Read(kind));
        }
        if l.shaders
            .iter()
            .any(|&(a, b)| touches(&prefix.written, a, b))
        {
            return Some(Why::Shaders);
        }
        if l.ahead.iter().any(|&(a, b)| touches(&prefix.touched, a, b)) {
            return Some(Why::Ahead);
        }
    }
    None
}

pub(in crate::host) fn cut(
    lots: &[Lot],
    groups: usize,
    least: u64,
    mut refused: impl FnMut(Why),
) -> (Vec<usize>, usize) {
    let n = lots.len();
    let total: u64 = lots.iter().map(|l| l.weight).sum();
    if n < 2 || total < least {
        return (vec![0, n], 0);
    }
    let targets: Vec<u64> = (1..groups).map(|k| total >> (groups - k)).collect();
    let mut bounds = vec![0];
    let mut prefix = Prefix::default();
    let (mut t, mut weight, mut covered, mut tries) = (0, 0u64, 0, 0);
    for j in 1..n {
        weight += lots[j - 1].weight;
        if t >= targets.len() {
            break;
        }
        if weight < targets[t] {
            continue;
        }
        prefix.take(&lots[covered..j]);
        covered = j;
        match refusal(&prefix, &lots[j..]) {
            None => {
                bounds.push(j);
                while t < targets.len() && weight >= targets[t] {
                    t += 1;
                }
            }
            Some(why) => {
                refused(why);
                tries += 1;
                if tries >= TRIES {
                    break;
                }
            }
        }
    }
    bounds.push(n);
    (bounds, targets.len() - t)
}

pub(in crate::host) fn subdivide(
    lots: &[Lot],
    bounds: &mut Vec<usize>,
    stride: usize,
    counts: impl Iterator<Item = usize>,
) -> bool {
    let original = bounds.len();
    let mut prefix = Prefix::default();
    let mut covered = 0;
    let mut pending = 0;
    for (at, count) in counts.enumerate() {
        if pending < stride || count == 0 {
            pending += count;
            continue;
        }
        pending = count;
        let Err(slot) = bounds.binary_search(&at) else {
            continue;
        };
        prefix.take(&lots[covered..at]);
        covered = at;
        if let Some(why) = refusal(&prefix, &lots[at..]) {
            refused(why);
        } else {
            bounds.insert(slot, at);
        }
    }
    bounds.len() > original
}

pub(in crate::host) fn named_twice<T: PartialEq>(lists: &[T]) -> bool {
    lists
        .iter()
        .enumerate()
        .any(|(i, l)| lists[..i].contains(l))
}

#[derive(Default)]
pub(in crate::host) struct Seen {
    pub(in crate::host) queue: usize,
    pub(in crate::host) fence: u64,
    pub(in crate::host) wrote: Vec<(usize, usize)>,
}

const CALLS: usize = 0;
const LIGHT: usize = 1;
const SPLIT: usize = 2;
const AHEAD: usize = 3;
const OVERLAP_US: usize = 4;
const PLAN_US: usize = 5;
const MISSED: usize = 6;
const WAITED: usize = 7;
const UNSENT: usize = 8;
const ORDER: usize = 9;
const TWICE: usize = 10;
const RUN: usize = 11;
const SETUP: usize = 12;
const OPEN: usize = 13;
const READ_REFRESH: usize = 14;
const READ_FILL: usize = 15;
const READ_COPY: usize = 16;
const READ_HOST: usize = 17;
const SHADERS: usize = 18;
const WRITE_AHEAD: usize = 19;
const HEAP_REFRESH: usize = 20;
const N: usize = 21;

static TOTAL: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static FIRST_FRAME: AtomicU64 = AtomicU64::new(0);

fn add(i: usize, n: u64) {
    TOTAL[i].fetch_add(n, Relaxed);
}

fn slot(why: Why) -> usize {
    match why {
        Why::Twice => TWICE,
        Why::Run => RUN,
        Why::Setup => SETUP,
        Why::Open => OPEN,
        Why::Read(Kind::Refresh) => READ_REFRESH,
        Why::Read(Kind::Fill) => READ_FILL,
        Why::Read(Kind::Copy) => READ_COPY,
        Why::Read(Kind::Host) => READ_HOST,
        Why::Shaders => SHADERS,
        Why::Ahead => WRITE_AHEAD,
        Why::HeapRefresh => HEAP_REFRESH,
    }
}

pub(in crate::host) fn looked() {
    line_due();
    add(CALLS, 1);
}

pub(in crate::host) fn refused(why: Why) {
    add(slot(why), 1);
}

pub(in crate::host) fn planned(started: Instant, light: bool, missed: usize) {
    add(PLAN_US, started.elapsed().as_micros() as u64);
    add(LIGHT, u64::from(light));
    add(MISSED, missed as u64);
}

thread_local! {
    static IN_CALL: Cell<bool> = const { Cell::new(false) };
    static LATER: Cell<bool> = const { Cell::new(false) };
    static ON_QUEUE: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub(in crate::host) fn waited() {
    if LATER.with(Cell::get) {
        add(WAITED, 1);
    }
}

pub(in crate::host) fn on_queue() {
    if IN_CALL.with(Cell::get) {
        ON_QUEUE.with(|c| c.set(Some(Instant::now())));
        LATER.with(|c| c.set(true));
    }
}

pub(in crate::host) struct Call {
    first: Option<Instant>,
    last: Option<(usize, u64)>,
    wrote: Vec<(usize, usize)>,
    groups: usize,
}

impl Call {
    pub(in crate::host) fn begin() -> Call {
        IN_CALL.with(|c| c.set(true));
        ON_QUEUE.with(|c| c.set(None));
        Call {
            first: None,
            last: None,
            wrote: Vec::new(),
            groups: 0,
        }
    }

    pub(in crate::host) fn sent(&mut self, g: usize, seen: &Seen, rest: &[Lot]) {
        self.groups += 1;
        if self.first.is_none() {
            self.first = ON_QUEUE.with(Cell::get);
        }
        if let Some((queue, fence)) = self.last
            && (queue != seen.queue || seen.fence <= fence)
        {
            add(ORDER, 1);
            say_once(format_args!(
                "group {g} went to host queue {} with fence {} after host queue {queue} fence {fence}",
                seen.queue, seen.fence
            ));
        }
        self.last = Some((seen.queue, seen.fence));
        if rest.is_empty() {
            return;
        }
        join_ranges(
            &mut self.wrote,
            seen.wrote.iter().map(|&(a, b)| pages(a, b)),
        );
        if let Some((from, to)) = meets(&self.wrote, rest) {
            add(UNSENT, 1);
            say_once(format_args!(
                "after group {g}, a later group reads or writes [{from:#x}, {to:#x}), on a page the groups sent so far write"
            ));
        }
    }
}

fn meets(wrote: &[(usize, usize)], rest: &[Lot]) -> Option<(usize, usize)> {
    rest.iter()
        .flat_map(|l| {
            l.reads
                .iter()
                .map(|&(a, b, _)| (a, b))
                .chain(l.shaders.iter().copied())
                .chain(l.ahead.iter().copied())
        })
        .find(|&(a, b)| touches(wrote, a, b))
}

impl Drop for Call {
    fn drop(&mut self) {
        IN_CALL.with(|c| c.set(false));
        LATER.with(|c| c.set(false));
        let last = ON_QUEUE.with(|c| c.take());
        if self.groups > 1 {
            add(SPLIT, 1);
            add(AHEAD, (self.groups - 1) as u64);
            if let (Some(first), Some(last)) = (self.first, last) {
                add(OVERLAP_US, last.duration_since(first).as_micros() as u64);
            }
        }
    }
}

fn say_once(what: std::fmt::Arguments) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 16 {
        tracing::warn!(target: "kelvaroq_gpu::host", "send early (KELVAROQ_SEND_EARLY={}): {what}", name(mode()));
    }
}

fn line_due() {
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    static SHOWN: std::sync::Mutex<([u64; N], u64)> = std::sync::Mutex::new(([0; N], 0));
    let now = crate::host::now_ms();
    let last = LAST_MS.load(Relaxed);
    if now < last + 5_000
        || LAST_MS
            .compare_exchange(last, now, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    let total: [u64; N] = std::array::from_fn(|i| TOTAL[i].load(Relaxed));
    let frame = crate::submission::frame::current();
    let (d, frames) = {
        let mut shown = SHOWN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let since = if shown.1 == 0 {
            FIRST_FRAME.load(Relaxed)
        } else {
            shown.1
        };
        let d: [u64; N] = std::array::from_fn(|i| total[i].saturating_sub(shown.0[i]));
        *shown = (total, frame.max(1));
        (d, frame.saturating_sub(since).max(1) as f64)
    };
    line(&d, frames);
}

fn line(d: &[u64; N], frames: f64) {
    let per = |n: u64| n as f64 / frames;
    let ms = |us: u64| us as f64 / 1e3 / frames;
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "send early (KELVAROQ_SEND_EARLY={}) per frame: {:.2} calls in groups, {:.2} groups sent ahead of their call's last, \
         {:.2} ms from a call's first group on the queue to its last, {:.3} ms planning; over {frames:.0} frames: {} calls \
         looked at, {} too light, {} targets missed, {} later groups waited for flights; cuts refused: named twice {}, work \
         that may write title memory {}, setup list {}, open write lock {}, a later read of an earlier write (refresh {}, \
         fill {}, buffer copy {}, host read {}), shader writes over an earlier write {}, a write ahead over an earlier use \
         {}; must be 0: a later group meeting what an earlier one wrote {}, groups out of order {}; \
         cuts refused for heap refreshes {}",
        name(mode()),
        per(d[SPLIT]),
        per(d[AHEAD]),
        ms(d[OVERLAP_US]),
        ms(d[PLAN_US]),
        d[CALLS],
        d[LIGHT],
        d[MISSED],
        d[WAITED],
        d[TWICE],
        d[RUN],
        d[SETUP],
        d[OPEN],
        d[READ_REFRESH],
        d[READ_FILL],
        d[READ_COPY],
        d[READ_HOST],
        d[SHADERS],
        d[WRITE_AHEAD],
        d[UNSENT],
        d[ORDER],
        d[HEAP_REFRESH],
    );
}

pub(crate) fn said() -> String {
    let t: [u64; N] = std::array::from_fn(|i| TOTAL[i].load(Relaxed));
    let frames = crate::submission::frame::current()
        .saturating_sub(FIRST_FRAME.load(Relaxed))
        .max(1) as f64;
    format!(
        "{}; {} calls in groups, {} groups ahead ({:.2} a frame), {:.2} ms a frame from a call's first group to its last; \
         refused: twice {}, run {}, setup {}, open {}, reads {}, shaders {}, ahead {}; later groups that waited {}; \
         must be 0: {} {}; cuts refused for heap refreshes {}",
        name(mode()),
        t[SPLIT],
        t[AHEAD],
        t[AHEAD] as f64 / frames,
        t[OVERLAP_US] as f64 / 1e3 / frames,
        t[TWICE],
        t[RUN],
        t[SETUP],
        t[OPEN],
        t[READ_REFRESH] + t[READ_FILL] + t[READ_COPY] + t[READ_HOST],
        t[SHADERS],
        t[WRITE_AHEAD],
        t[WAITED],
        t[UNSENT],
        t[ORDER],
        t[HEAP_REFRESH],
    )
}
