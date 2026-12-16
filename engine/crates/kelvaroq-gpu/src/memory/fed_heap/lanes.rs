// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::kept::{HOLE_MOST, KEPT_MOST, Kept};
use super::{EVENTS, Event, Feed, Outside, QUEUED, Queued, SLEEP_MS, SPINS, YIELDS};
use crate::diag::lock_waits::Lock as LockKind;
use crate::memory::staging::{Made, Piece, Want};

mod tickets;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !wanted(std::env::var_os("KELVAROQ_FEED_LANES").as_deref()) {
            return false;
        }
        let (coalescing, outside) = (super::coalesce::on(), super::fill_out());
        if !(coalescing && outside) {
            tracing::warn!(
                coalescing,
                outside,
                "the fed graphics heap: the lanes are refused, they need the kept ranges and the bytes taken \
                 outside the lock (KELVAROQ_FEED_COALESCE and KELVAROQ_FEED_FILL_OUT not 0)"
            );
            return false;
        }
        tracing::info!(
            "the fed graphics heap: small ranges taken in their thread's lane, replayed at the send in ticket order"
        );
        true
    })
}

fn wanted(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

fn borrow_requested(value: Option<&std::ffi::OsStr>, mode: super::coalesce::Split) -> bool {
    mode != super::coalesce::Split::Off && value.is_some_and(|v| v == "1")
}

fn borrowed_replay() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var_os("KELVAROQ_FEED_BORROW_LANES");
        let borrow = borrow_requested(value.as_deref(), super::coalesce::split());
        if value.is_some() {
            tracing::info!(borrow, "fed heap: borrowing captured lanes during replay");
        }
        borrow
    })
}

pub(super) fn send_unlocked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = wanted(std::env::var_os("KELVAROQ_FEED_SEND_UNLOCKED").as_deref());
        tracing::info!(
            on,
            "the fed graphics heap: a send replays the lanes with the feed's lock let go, taken to take the \
             queue and to cut upload memory (KELVAROQ_FEED_SEND_UNLOCKED=0: the whole replay under it)"
        );
        on
    })
}

const PENDING: u64 = u64::MAX;
pub(super) const LANE_MOST: usize = 1 << 20;
const ATTEMPTS: usize = 4;
const SPARES_MOST: usize = 64;
const QUEUE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    ticket: u64,
    at: u64,
    from: u32,
    len: u32,
}

#[derive(Default)]
pub(super) struct Batch {
    entries: Vec<Entry>,
    pub(super) bytes: Vec<u8>,
}

impl Batch {
    const fn new() -> Batch {
        Batch {
            entries: Vec::new(),
            bytes: Vec::new(),
        }
    }

    fn bytes_of(&self, e: &Entry) -> &[u8] {
        &self.bytes[e.from as usize..e.from as usize + e.len as usize]
    }

    fn split(&mut self, cut: u64, rest: &mut Batch) -> usize {
        let keep = self.entries.partition_point(|e| e.ticket < cut);
        let Some(first) = self.entries.get(keep) else {
            return 0;
        };
        let base = first.from;
        rest.bytes.extend_from_slice(&self.bytes[base as usize..]);
        rest.entries
            .extend(self.entries[keep..].iter().map(|e| Entry {
                from: e.from - base,
                ..*e
            }));
        let moved = self.entries.len() - keep;
        self.entries.truncate(keep);
        self.bytes.truncate(base as usize);
        moved
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.bytes.clear();
    }
}

const LANE_COUNTS: usize = 2 * EVENTS + 5;
const REFUSED: usize = 2 * EVENTS;
const TOO_LARGE: usize = 2 * EVENTS + 2;
const CAPPED: usize = 2 * EVENTS + 3;
const CHANGED: usize = 2 * EVENTS + 4;

#[repr(align(128))]
pub(super) struct Lane {
    busy: AtomicU64,
    sleepers: AtomicU32,
    gone: AtomicBool,
    retired: AtomicBool,
    batch: Mutex<Batch>,
    counts: [AtomicU64; LANE_COUNTS],
}

impl Lane {
    fn new() -> Lane {
        Lane {
            busy: AtomicU64::new(0),
            sleepers: AtomicU32::new(0),
            gone: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            batch: Mutex::new(Batch::new()),
            counts: [const { AtomicU64::new(0) }; LANE_COUNTS],
        }
    }

    fn batch(&self) -> std::sync::MutexGuard<'_, Batch> {
        self.batch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn count(&self, at: usize, n: u64) {
        self.counts[at].fetch_add(n, Ordering::Relaxed);
    }

    fn idle(&self) {
        self.busy.store(0, Ordering::SeqCst);
        if self.sleepers.load(Ordering::SeqCst) != 0 {
            super::wake(&self.busy);
        }
    }
}

fn blocks(busy: u64, cut: u64) -> bool {
    busy == PENDING || (busy != 0 && busy < cut)
}

fn wait_lane(lane: &Lane, cut: u64) -> bool {
    let (mut spun, mut yielded, mut waited) = (0u32, 0u32, false);
    loop {
        let busy = lane.busy.load(Ordering::SeqCst);
        if !blocks(busy, cut) {
            return waited;
        }
        waited = true;
        if spun < SPINS {
            std::hint::spin_loop();
            spun += 1;
        } else if yielded < YIELDS {
            std::thread::yield_now();
            yielded += 1;
        } else {
            lane.sleepers.fetch_add(1, Ordering::SeqCst);
            let busy = lane.busy.load(Ordering::SeqCst);
            if blocks(busy, cut) {
                super::sleep_on(&lane.busy, busy, SLEEP_MS);
            }
            lane.sleepers.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Locked {
    Changed,
    Capped,
}

struct Own {
    generation: u64,
    ranges: Option<Arc<[(usize, usize)]>>,
}

impl Own {
    const fn new() -> Own {
        Own {
            generation: 1,
            ranges: None,
        }
    }
}

pub(super) struct Lanes {
    ticket: AtomicU64,
    generation: AtomicU64,
    own: RwLock<Option<Arc<[(usize, usize)]>>>,
    lanes: Mutex<Vec<&'static Lane>>,
    reused: AtomicU64,
}

pub(super) static LANES: Lanes = Lanes::new();

pub(crate) fn lane_counts() -> Option<(usize, u64)> {
    let lanes = LANES.lanes.try_lock().ok()?;
    Some((lanes.len(), LANES.reused.load(Ordering::Relaxed)))
}

impl Lanes {
    const fn new() -> Lanes {
        Lanes {
            ticket: AtomicU64::new(1),
            generation: AtomicU64::new(0),
            own: RwLock::new(None),
            lanes: Mutex::new(Vec::new()),
            reused: AtomicU64::new(0),
        }
    }

    fn lanes(&self) -> std::sync::MutexGuard<'_, Vec<&'static Lane>> {
        self.lanes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn ticket(&self) -> u64 {
        self.ticket.fetch_add(1, Ordering::SeqCst)
    }

    fn lane(&self) -> &'static Lane {
        self.register(crate::diag::long_session::enabled())
    }

    fn register(&self, reuse: bool) -> &'static Lane {
        if reuse {
            for &lane in self.lanes().iter() {
                if !lane.gone.load(Ordering::Acquire) {
                    continue;
                }
                let Ok(batch) = lane.batch.try_lock() else {
                    continue;
                };
                if batch.entries.is_empty() && lane.busy.load(Ordering::SeqCst) == 0 {
                    lane.gone.store(false, Ordering::Relaxed);
                    lane.retired.store(false, Ordering::Relaxed);
                    self.reused.fetch_add(1, Ordering::Relaxed);
                    return lane;
                }
            }
        }
        let lane: &'static Lane = Box::leak(Box::new(Lane::new()));
        self.lanes().push(lane);
        lane
    }

    pub(super) fn own_begin(&self, ranges: &[(usize, usize)]) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.own.write().unwrap_or_else(PoisonError::into_inner) = Some(ranges.into());
    }

    pub(super) fn own_end(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn announce(
        &self,
        lane: &Lane,
        own: &mut Own,
        (start, from, to): (usize, usize, usize),
        mut take: impl FnMut(usize, *mut u8, usize),
    ) -> Result<(u64, u64), Locked> {
        for _ in 0..ATTEMPTS {
            let generation = self.generation.load(Ordering::SeqCst);
            if generation & 1 != 0 {
                return Err(Locked::Changed);
            }
            if own.generation != generation {
                own.ranges = self
                    .own
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                own.generation = generation;
            }
            lane.busy.store(PENDING, Ordering::SeqCst);
            let ticket = self.ticket();
            lane.busy.store(ticket, Ordering::SeqCst);
            if self.generation.load(Ordering::SeqCst) != generation {
                lane.idle();
                continue;
            }
            let mut batch = lane.batch();
            if batch.bytes.len() + (to - from) > LANE_MOST {
                drop(batch);
                lane.idle();
                return Err(Locked::Capped);
            }
            batch.bytes.reserve(to - from);
            let (mut ranges, mut bytes) = (0, 0);
            for (a, b) in Outside::new(from, to, own.ranges.as_deref().unwrap_or(&[])) {
                let place = batch.bytes.len();
                unsafe {
                    take(a, batch.bytes.as_mut_ptr().add(place), b - a);
                    batch.bytes.set_len(place + (b - a));
                }
                batch.entries.push(Entry {
                    ticket,
                    at: (a - start) as u64,
                    from: place as u32,
                    len: (b - a) as u32,
                });
                ranges += 1;
                bytes += (b - a) as u64;
            }
            drop(batch);
            lane.idle();
            return Ok((ranges, bytes));
        }
        Err(Locked::Changed)
    }

    fn wait_below(&self, cut: u64, lanes: &[&'static Lane]) -> u64 {
        lanes
            .iter()
            .map(|lane| u64::from(wait_lane(lane, cut)))
            .sum()
    }

    fn take_below(
        &self,
        cut: u64,
        lanes: &[&'static Lane],
        taken: &mut Vec<Batch>,
        spares: &mut Vec<Batch>,
    ) -> u64 {
        let mut left = 0;
        for lane in lanes {
            if lane.retired.load(Ordering::Relaxed) {
                continue;
            }
            let mut batch = lane.batch();
            if batch.entries.is_empty() {
                if lane.gone.load(Ordering::Acquire) {
                    let old = std::mem::take(&mut *batch);
                    lane.retired.store(true, Ordering::Relaxed);
                    drop(batch);
                    drop(old);
                }
                continue;
            }
            let mut full = spares.pop().unwrap_or_default();
            std::mem::swap(&mut *batch, &mut full);
            left += full.split(cut, &mut batch) as u64;
            drop(batch);
            if full.entries.is_empty() {
                spares.push(full);
            } else {
                taken.push(full);
            }
        }
        left
    }
}

fn merge(
    steps: &mut Vec<(u64, u32, u32)>,
    offsets: &mut Vec<u32>,
    taken: &[Batch],
    queue: impl Iterator<Item = u64> + Clone,
) {
    if tickets::enabled() {
        tickets::merge(steps, offsets, taken, queue);
    } else if super::coalesce::split() == super::coalesce::Split::Off {
        merge_sorted(steps, taken, queue);
    } else {
        merge_by_ticket(steps, taken, queue);
    }
}

fn merge_sorted(steps: &mut Vec<(u64, u32, u32)>, taken: &[Batch], queue: impl Iterator<Item = u64>) {
    steps.clear();
    for (b, batch) in taken.iter().enumerate() {
        steps.extend(
            batch
                .entries
                .iter()
                .enumerate()
                .map(|(i, e)| (e.ticket, b as u32, i as u32)),
        );
    }
    steps.extend(queue.enumerate().map(|(i, t)| (t, QUEUE, i as u32)));
    steps.sort_unstable();
}

mod runs;

fn merge_by_ticket(steps: &mut Vec<(u64, u32, u32)>, taken: &[Batch], queue: impl Iterator<Item = u64>) {
    merge_sources(steps, taken, queue, runs::enabled());
}

fn merge_sources(
    steps: &mut Vec<(u64, u32, u32)>,
    taken: &[Batch],
    queue: impl Iterator<Item = u64>,
    by_run: bool,
) {
    use std::cmp::Reverse;
    let queue: Vec<u64> = queue.collect();
    let ordered = queue.is_sorted()
        && taken
            .iter()
            .all(|b| b.entries.is_sorted_by_key(|e| e.ticket));
    if !ordered {
        merge_sorted(steps, taken, queue.into_iter());
        return;
    }
    steps.clear();
    steps.reserve(queue.len() + taken.iter().map(|b| b.entries.len()).sum::<usize>());
    let ticket_of = |source: u32, index: u32| -> Option<u64> {
        if source == QUEUE {
            queue.get(index as usize).copied()
        } else {
            taken[source as usize]
                .entries
                .get(index as usize)
                .map(|e| e.ticket)
        }
    };
    let mut heads: std::collections::BinaryHeap<Reverse<(u64, u32, u32)>> = (0..taken.len() as u32)
        .chain((!queue.is_empty()).then_some(QUEUE))
        .filter_map(|source| ticket_of(source, 0).map(|t| Reverse((t, source, 0))))
        .collect();
    if by_run {
        runs::drain(steps, &mut heads, ticket_of);
        return;
    }
    while let Some(Reverse(step)) = heads.pop() {
        steps.push(step);
        let (_, source, index) = step;
        if let Some(t) = ticket_of(source, index + 1) {
            heads.push(Reverse((t, source, index + 1)));
        }
    }
}

trait Sink {
    type Want;
    fn kept(&mut self) -> &mut Kept;
    fn borrow_lanes(&self) -> bool {
        false
    }
    fn send_kept(&mut self, lanes: &[Batch]) -> Result<(), Self::Want>;
    fn place(&self, index: usize) -> (u64, u64);
    fn queue(&mut self, index: usize);
    fn pad(&self) -> u64;
}

#[derive(Default)]
struct Replayed {
    ranges: u64,
    larger: u64,
    capped: u64,
    high: u64,
}

fn replay<S: Sink>(
    steps: &[(u64, u32, u32)],
    next: &mut usize,
    taken: &[Batch],
    sink: &mut S,
    done: &mut Replayed,
) -> Result<(), S::Want> {
    if sink.borrow_lanes() {
        replay_from::<true, _>(steps, next, taken, sink, done)
    } else {
        replay_from::<false, _>(steps, next, taken, sink, done)
    }
}

fn replay_from<const BORROW: bool, S: Sink>(
    steps: &[(u64, u32, u32)],
    next: &mut usize,
    taken: &[Batch],
    sink: &mut S,
    done: &mut Replayed,
) -> Result<(), S::Want> {
    let lanes = if BORROW { taken } else { &[] };
    while let Some(&(_, source, index)) = steps.get(*next) {
        let index = index as usize;
        if source == QUEUE {
            let (at, end) = sink.place(index);
            let pad = sink.pad();
            if sink.kept().meets(at, end, pad) {
                sink.send_kept(lanes)?;
                done.larger += 1;
            }
            sink.queue(index);
        } else {
            let batch = &taken[source as usize];
            let e = batch.entries[index];
            if !sink.kept().room(e.len as usize) {
                sink.send_kept(lanes)?;
                done.capped += 1;
            }
            let kept = sink.kept();
            if BORROW {
                kept.keep_lane(lanes, source, e.at, e.from, e.len);
            } else {
                kept.keep(e.at, e.len as usize)
                    .copy_from_slice(batch.bytes_of(&e));
            }
            done.ranges += 1;
            done.high = done.high.max(kept.held() as u64);
        }
        *next += 1;
    }
    sink.send_kept(lanes)
}

struct Fed<'a> {
    feed: &'a mut Feed,
    made: &'a mut Option<Made>,
    own: &'a [(usize, usize)],
    queue: &'a mut [Option<Queued>],
    pad: u64,
}

impl Sink for Fed<'_> {
    type Want = Want;

    fn kept(&mut self) -> &mut Kept {
        &mut self.feed.kept
    }

    fn send_kept(&mut self, _: &[Batch]) -> Result<(), Want> {
        self.feed.send_kept(self.made, self.own)
    }

    fn place(&self, index: usize) -> (u64, u64) {
        self.queue[index]
            .as_ref()
            .map_or((0, 0), |q| (q.at, q.at + q.len))
    }

    fn queue(&mut self, index: usize) {
        if let Some(q) = self.queue[index].take() {
            self.feed.queued.push(q);
        }
    }

    fn pad(&self) -> u64 {
        self.pad
    }
}

struct Unlocked<'a> {
    kept: &'a mut Kept,
    out: &'a mut Vec<Queued>,
    queue: &'a mut [Option<Queued>],
    own: &'a [(usize, usize)],
    start: usize,
    made: &'a mut Option<Made>,
    number: u64,
    pad: u64,
    borrow: bool,
}

impl Sink for Unlocked<'_> {
    type Want = Want;

    fn kept(&mut self) -> &mut Kept {
        &mut *self.kept
    }

    fn borrow_lanes(&self) -> bool {
        self.borrow
    }

    fn send_kept(&mut self, lanes: &[Batch]) -> Result<(), Want> {
        let (start, made, number, out) = (self.start, &mut *self.made, self.number, &mut *self.out);
        let borrowed = self.kept.borrowed_bytes();
        let mode = super::coalesce::split();
        let holes = super::coalesce::holes(start, self.own);
        let mut cut = |len| -> Result<Piece, Want> {
            let mut feed = super::feed_counted(LockKind::FeedSend);
            let piece = feed.staging.cut_from(len, made)?;
            feed.staging.taken(piece.arena, number);
            Ok(piece)
        };
        if lanes.is_empty() && self.kept.held() >= super::kept::JOB_BYTES as usize
            && mode != super::coalesce::Split::Off && crate::host::ahead::available()
            && let Some(credit) = crate::host::ahead::try_reserve()
        {
            let len = self.kept.plan_packed(holes);
            let piece = cut(len)?;
            unsafe { super::coalesce::send_ahead(credit, self.kept, start, piece, len, out) };
            return Ok(());
        }
        super::coalesce::send_kept_as(
            mode,
            &mut *self.kept,
            lanes,
            holes,
            |at, into| crate::memory::census_paths::kept(|| super::take(start + at as usize, into.as_mut_ptr(), into.len())),
            |len| cut(len).map(|p| (p.data, p)),
            |piece, span, first| out.push(super::coalesce::copy_of(piece, span, first)),
        )?;
        if borrowed != 0 {
            count(C_BORROWED, borrowed as u64);
        }
        Ok(())
    }

    fn place(&self, index: usize) -> (u64, u64) {
        self.queue[index]
            .as_ref()
            .map_or((0, 0), |q| (q.at, q.at + q.len))
    }

    fn queue(&mut self, index: usize) {
        if let Some(q) = self.queue[index].take() {
            self.out.push(q);
        }
    }

    fn pad(&self) -> u64 {
        self.pad
    }
}

struct Sender {
    lanes: Vec<&'static Lane>,
    taken: Vec<Batch>,
    spares: Vec<Batch>,
    queue: Vec<Option<Queued>>,
    steps: Vec<(u64, u32, u32)>,
    offsets: Vec<u32>,
    kept: Kept,
    own: Vec<(usize, usize)>,
}

static SENDER: Mutex<Sender> = Mutex::new(Sender {
    lanes: Vec::new(),
    taken: Vec::new(),
    spares: Vec::new(),
    queue: Vec::new(),
    steps: Vec::new(),
    offsets: Vec::new(),
    kept: Kept::new(),
    own: Vec::new(),
});

static COUNTS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
const C_RANGES: usize = 0;
const C_BYTES: usize = 1;
const C_LARGE: usize = 2;
const C_CAPPED: usize = 3;
const C_CHANGED: usize = 4;
const C_WAITS: usize = 5;
const C_WAITED_NS: usize = 6;
const C_LEFT: usize = 7;
const C_HELD_NS: usize = 8;
const C_UNLOCKED_NS: usize = 9;
const C_BORROWED: usize = 10;

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

thread_local! {
    static HOLD: RefCell<Option<Hold>> = const { RefCell::new(None) };
}

struct Hold {
    lane: &'static Lane,
    own: Own,
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.lane.gone.store(true, Ordering::Release);
    }
}

pub(super) fn written((start, from, to): (usize, usize, usize), event: Event) -> bool {
    HOLD.try_with(|hold| {
        let Ok(mut hold) = hold.try_borrow_mut() else {
            return false;
        };
        let hold = hold.get_or_insert_with(|| Hold {
            lane: LANES.lane(),
            own: Own::new(),
        });
        let lane = hold.lane;
        if to - from > KEPT_MOST {
            lane.count(TOO_LARGE, 1);
            return false;
        }
        match LANES.announce(lane, &mut hold.own, (start, from, to), super::take) {
            Ok((ranges, bytes)) => {
                lane.count(2 * event as usize, ranges);
                lane.count(2 * event as usize + 1, bytes);
                let refused = (to - from) as u64 - bytes;
                if refused > 0 {
                    lane.count(REFUSED, 1);
                    lane.count(REFUSED + 1, refused);
                }
                if ranges > 0 && !QUEUED.load(Ordering::SeqCst) {
                    QUEUED.store(true, Ordering::SeqCst);
                }
                true
            }
            Err(Locked::Capped) => {
                lane.count(CAPPED, 1);
                false
            }
            Err(Locked::Changed) => {
                lane.count(CHANGED, 1);
                false
            }
        }
    })
    .unwrap_or(false)
}

pub(super) fn gather(number: u64) -> Option<(Vec<Queued>, ID3D12Resource)> {
    let mut sender = SENDER.lock().unwrap_or_else(PoisonError::into_inner);
    let s = &mut *sender;
    QUEUED.store(false, Ordering::SeqCst);
    let cut = LANES.ticket.load(Ordering::SeqCst);
    s.lanes.clear();
    s.lanes.extend_from_slice(&LANES.lanes());
    let asked = Instant::now();
    let waits = LANES.wait_below(cut, &s.lanes);
    if waits > 0 {
        count(C_WAITS, waits);
        count(C_WAITED_NS, asked.elapsed().as_nanos() as u64);
    }
    let left = LANES.take_below(cut, &s.lanes, &mut s.taken, &mut s.spares);
    if send_unlocked() {
        return gather_unlocked(number, s, cut, left);
    }
    let mut left = left;

    let mut made: Option<Made> = None;
    let mut feed = super::feed_counted(LockKind::FeedSend);
    let mut held = Instant::now();
    let Some(buffer) = feed.heap.as_ref().map(|h| h.shadow.buffer.clone()) else {
        QUEUED.store(true, Ordering::SeqCst);
        return None;
    };
    let below = feed.queued.partition_point(|q| q.order < cut);
    debug_assert!(feed.queued.windows(2).all(|w| w[0].order <= w[1].order));
    s.queue.clear();
    s.queue.extend(feed.queued.drain(..below).map(Some));
    merge(
        &mut s.steps,
        &mut s.offsets,
        &s.taken,
        s.queue.iter().map(|q| q.as_ref().map_or(0, |q| q.order)),
    );
    let pad = if super::coalesce::gaps() {
        HOLE_MOST
    } else {
        0
    };
    let (mut out, mut next, mut done) = (super::room::gathered(), 0, Replayed::default());
    out.reserve(s.steps.len());
    loop {
        let queued = std::mem::replace(&mut feed.queued, out);
        let own = std::mem::take(&mut feed.cards_own);
        let replayed = {
            let mut sink = Fed {
                feed: &mut feed,
                made: &mut made,
                own: &own,
                queue: &mut s.queue,
                pad,
            };
            replay(&s.steps, &mut next, &s.taken, &mut sink, &mut done)
        };
        feed.cards_own = own;
        out = std::mem::replace(&mut feed.queued, queued);
        let Err(want) = replayed else { break };
        drop(feed);
        count(C_HELD_NS, held.elapsed().as_nanos() as u64);
        drop(made.take());
        made = want.make();
        feed = super::feed_counted(LockKind::FeedSend);
        held = Instant::now();
        if made.is_none() {
            super::no_upload_memory();
            for &(_, source, index) in &s.steps[next..] {
                if let Some(q) = (source == QUEUE)
                    .then(|| s.queue[index as usize].take())
                    .flatten()
                {
                    out.push(q);
                }
            }
            feed.kept.clear();
            break;
        }
    }
    for q in out.iter().filter(|q| q.cut) {
        feed.staging.taken(q.arena, number);
    }
    left += feed.queued.len() as u64;
    if left > 0 {
        QUEUED.store(true, Ordering::SeqCst);
    }
    drop(feed);
    count(C_HELD_NS, held.elapsed().as_nanos() as u64);
    drop(made);
    count(C_LEFT, left);
    super::coalesce::replayed(done.ranges, done.larger, done.capped, done.high);
    for mut batch in s.taken.drain(..) {
        batch.clear();
        if s.spares.len() < SPARES_MOST {
            s.spares.push(batch);
        }
    }
    s.queue.clear();
    Some((out, buffer))
}

fn drain_below<T>(
    queue: &mut Vec<T>,
    cut: u64,
    order: impl Fn(&T) -> u64,
    into: impl FnMut(T),
) -> u64 {
    let below = queue.partition_point(|q| order(q) < cut);
    queue.drain(..below).for_each(into);
    queue.len() as u64
}

fn gather_unlocked(
    number: u64,
    s: &mut Sender,
    cut: u64,
    mut left: u64,
) -> Option<(Vec<Queued>, ID3D12Resource)> {
    let (buffer, start) = {
        let mut feed = super::feed_counted(LockKind::FeedSend);
        let held = Instant::now();
        let Some((buffer, start)) = feed
            .heap
            .as_ref()
            .map(|h| (h.shadow.buffer.clone(), h.start))
        else {
            QUEUED.store(true, Ordering::SeqCst);
            return None;
        };
        let Feed {
            queued,
            staging,
            cards_own,
            ..
        } = &mut *feed;
        debug_assert!(queued.windows(2).all(|w| w[0].order <= w[1].order));
        s.queue.clear();
        left += drain_below(
            queued,
            cut,
            |q| q.order,
            |q| {
                if q.cut {
                    staging.taken(q.arena, number);
                }
                s.queue.push(Some(q));
            },
        );
        s.own.clear();
        s.own.extend_from_slice(cards_own);
        drop(feed);
        count(C_HELD_NS, held.elapsed().as_nanos() as u64);
        (buffer, start)
    };
    merge(
        &mut s.steps,
        &mut s.offsets,
        &s.taken,
        s.queue.iter().map(|q| q.as_ref().map_or(0, |q| q.order)),
    );
    let pad = if super::coalesce::gaps() {
        HOLE_MOST
    } else {
        0
    };
    let borrow = borrowed_replay();
    let replaying = Instant::now();
    let mut made: Option<Made> = None;
    let (mut out, mut next, mut done) = (super::room::gathered(), 0, Replayed::default());
    out.reserve(s.steps.len());
    loop {
        let replayed = {
            let mut sink = Unlocked {
                kept: &mut s.kept,
                out: &mut out,
                queue: &mut s.queue,
                own: &s.own,
                start,
                made: &mut made,
                number,
                pad,
                borrow,
            };
            replay(&s.steps, &mut next, &s.taken, &mut sink, &mut done)
        };
        let Err(want) = replayed else { break };
        drop(made.take());
        made = want.make();
        if made.is_none() {
            super::no_upload_memory();
            for &(_, source, index) in &s.steps[next..] {
                if let Some(q) = (source == QUEUE)
                    .then(|| s.queue[index as usize].take())
                    .flatten()
                {
                    out.push(q);
                }
            }
            s.kept.clear();
            break;
        }
    }
    drop(made);
    count(C_UNLOCKED_NS, replaying.elapsed().as_nanos() as u64);
    if left > 0 {
        QUEUED.store(true, Ordering::SeqCst);
    }
    count(C_LEFT, left);
    super::coalesce::replayed(done.ranges, done.larger, done.capped, done.high);
    for mut batch in s.taken.drain(..) {
        batch.clear();
        if s.spares.len() < SPARES_MOST {
            s.spares.push(batch);
        }
    }
    s.queue.clear();
    Some((out, buffer))
}

pub(super) fn fold() {
    for lane in LANES.lanes().iter() {
        let c: [u64; LANE_COUNTS] =
            std::array::from_fn(|i| lane.counts[i].swap(0, Ordering::Relaxed));
        for e in 0..EVENTS {
            if c[2 * e] > 0 {
                super::count(2 * e, c[2 * e]);
                super::count(2 * e + 1, c[2 * e + 1]);
                count(C_RANGES, c[2 * e]);
                count(C_BYTES, c[2 * e + 1]);
            }
        }
        super::count(super::REFUSED, c[REFUSED]);
        super::count(super::REFUSED + 1, c[REFUSED + 1]);
        count(C_LARGE, c[TOO_LARGE]);
        count(C_CAPPED, c[CAPPED]);
        count(C_CHANGED, c[CHANGED]);
    }
}

struct Summed {
    since: Option<Instant>,
    frames: f64,
    counts: [u64; 11],
}

static SUMMED: Mutex<Summed> = Mutex::new(Summed {
    since: None,
    frames: 0.0,
    counts: [0; 11],
});

pub(super) fn line(frames: f64) {
    if !on() {
        return;
    }
    let mut s = SUMMED.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let since = *s.since.get_or_insert(now);
    s.frames += frames;
    for (sum, c) in s.counts.iter_mut().zip(&COUNTS) {
        *sum += c.swap(0, Ordering::Relaxed);
    }
    if now - since < Duration::from_secs(5) || s.frames < 1.0 {
        return;
    }
    let f = s.frames;
    let [
        ranges,
        bytes,
        large,
        capped,
        changed,
        waits,
        waited_ns,
        left,
        held_ns,
        unlocked_ns,
        borrowed,
    ] = s.counts.map(|v| v as f64 / f);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the fed heap's lanes per frame over {f:.0} frames: {ranges:.0} ranges taken in their thread's lane ({:.1} KB); \
         under the feed's lock instead {large:.0} too large, {capped:.2} at a lane's cap, {changed:.2} while the card's \
         own ranges changed; the send waited {waits:.2} times for a lane still taking its bytes ({:.1} microseconds), \
         held the feed's lock {:.3} ms, replayed with it let go {:.3} ms, left {left:.1} entries for the next send; \
         {} lanes",
        bytes / 1e3,
        waited_ns / 1e3,
        held_ns / 1e6,
        unlocked_ns / 1e6,
        LANES.lanes().len(),
    );
    if borrowed > 0.0 {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            "fed heap: {borrowed:.0} lane bytes borrowed per frame over {f:.0} frames"
        );
    }
    *s = Summed {
        since: Some(now),
        frames: 0.0,
        counts: [0; 11],
    };
}
