// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::{CopyClass, CopyLent, CopyUp};
use crate::memory::shadow::Shadow;
use crate::memory::staging::{Made, Piece, Staging, Want};

mod card_written;
pub(crate) mod coalesce;
mod kept;
mod lanes;
mod room;
use kept::Kept;
pub(crate) use lanes::lane_counts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    WriteBack,
    Flip,
    TransientRelease,
    TransientKick,
    TransientRetired,
    Material,
    RecordPool,
    InstanceLists,
    Layer,
}

const EVENTS: usize = 9;

static HOOKED: AtomicBool = AtomicBool::new(false);

static NOT_FED: AtomicBool = AtomicBool::new(false);

pub fn hooked() {
    HOOKED.store(true, Ordering::Relaxed);
}

pub fn on() -> bool {
    HOOKED.load(Ordering::Relaxed) && !NOT_FED.load(Ordering::Acquire)
}

pub(crate) fn feeding(start: u64, len: u64) -> bool {
    if NOT_FED.load(Ordering::Acquire) {
        return false;
    }
    if made() {
        return true;
    }
    if !HOOKED.load(Ordering::Relaxed) {
        refused(
            start,
            len,
            "the heap events' hooks, the title's statements that a range of the heap is written, are not all in \
             for this build (`apps/kelvaroq` `heap_events`)",
        );
        return false;
    }
    if !crate::textures::views::title_pages::shown(start as usize, len as usize) {
        refused(start, len, "the runtime's views do not show all of its memory");
        return false;
    }
    true
}

pub(crate) fn refused(start: u64, len: u64, why: &str) {
    if !NOT_FED.swap(true, Ordering::AcqRel) {
        tracing::warn!("the title's graphics heap {start:#x}+{len:#x} is not fed, its buffers have host copies of their own: {why}");
    }
}

pub(crate) fn made() -> bool {
    RANGE[1].load(Ordering::Acquire) != 0
}

pub(crate) fn beside(start: u64, len: u64) {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::warn!(
            "the title's graphics heap: a title buffer {start:#x}+{len:#x} outside the fed heap's range has a host copy of its own (said once)"
        )
    });
}

struct Queued {
    buffer: ID3D12Resource,
    offset: u64,
    arena: Option<usize>,
    at: u64,
    len: u64,
    fill: Option<(&'static Filler, u64)>,
    cut: bool,
    order: u64,
}

pub(crate) struct Filler {
    ticket: AtomicU64,
    sleepers: AtomicU32,
}

const SPINS: u32 = 512;
const YIELDS: u32 = 64;
const SLEEP_MS: u32 = 50;

impl Filler {
    const fn new() -> Self {
        Self {
            ticket: AtomicU64::new(0),
            sleepers: AtomicU32::new(0),
        }
    }

    fn filling(&self, ticket: u64) -> bool {
        self.ticket.load(Ordering::Acquire) == ticket
    }

    fn done(&self) {
        self.ticket.store(0, Ordering::SeqCst);
        if self.sleepers.load(Ordering::SeqCst) != 0 {
            wake(&self.ticket);
        }
    }

    fn wait(&self, ticket: u64) -> bool {
        let (waited, slept) = self.wait_with(ticket, SPINS, YIELDS, fill_sleep());
        if slept > 0 {
            fill_count(SLEPT, 1);
            fill_count(SLEPT_NS, slept);
        }
        waited
    }

    fn wait_with(&self, ticket: u64, spins: u32, yields: u32, sleep: bool) -> (bool, u64) {
        let waited = self.filling(ticket);
        let (mut spun, mut yielded, mut slept) = (0u32, 0u32, 0u64);
        while self.filling(ticket) {
            if spun < spins {
                std::hint::spin_loop();
                spun += 1;
            } else if !sleep || yielded < yields {
                std::thread::yield_now();
                yielded += 1;
            } else {
                slept += self.sleep(ticket);
            }
        }
        (waited, slept)
    }

    fn sleep(&self, ticket: u64) -> u64 {
        let start = std::time::Instant::now();
        self.sleepers.fetch_add(1, Ordering::SeqCst);
        if self.ticket.load(Ordering::SeqCst) == ticket {
            sleep_on(&self.ticket, ticket, SLEEP_MS);
        }
        self.sleepers.fetch_sub(1, Ordering::SeqCst);
        start.elapsed().as_nanos() as u64
    }
}

#[cfg(windows)]
fn sleep_on(at: &AtomicU64, value: u64, ms: u32) {
    use windows_sys::Win32::System::Threading::WaitOnAddress;
    unsafe {
        WaitOnAddress(
            at.as_ptr().cast(),
            (&raw const value).cast(),
            size_of::<u64>(),
            ms,
        );
    }
}

#[cfg(not(windows))]
fn sleep_on(_at: &AtomicU64, _value: u64, ms: u32) {
    std::thread::sleep(std::time::Duration::from_millis(u64::from(ms.min(1))));
}

#[cfg(windows)]
fn wake(at: &AtomicU64) {
    use windows_sys::Win32::System::Threading::WakeByAddressAll;
    unsafe { WakeByAddressAll(at.as_ptr().cast()) }
}

#[cfg(not(windows))]
fn wake(_at: &AtomicU64) {}

pub(crate) fn fill_sleep() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FEED_FILL_SLEEP").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "the fed graphics heap: a wait for a filler sleeps once its yields are spent"
        );
        on
    })
}

thread_local! {
    static FILLER: &'static Filler = Box::leak(Box::new(Filler::new()));
}

#[derive(Clone, Copy)]
struct Fill {
    from: usize,
    to: usize,
    filler: &'static Filler,
    ticket: u64,
}

pub(crate) fn fill_out() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FEED_FILL_OUT").is_none_or(|v| v != "0");
        tracing::info!(
            on,
            "the fed graphics heap: an announcement's bytes are taken after the feed's lock is let go, in the order of the \
             announcements, a range that meets one still being taken under the lock once that one is done \
             (KELVAROQ_FEED_FILL_OUT=0: all under the lock, as before)"
        );
        on
    })
}

fn meets_filling(filling: &[Fill], from: usize, to: usize) -> bool {
    filling.iter().any(|f| f.from < to && from < f.to && f.filler.filling(f.ticket))
}

fn wait_every(met: &[Fill]) -> bool {
    met.iter().fold(false, |waited, g| g.filler.wait(g.ticket) | waited)
}

struct Heap {
    start: usize,
    end: usize,
    shadow: Arc<Shadow>,
}

struct Feed {
    heap: Option<Heap>,
    queued: Vec<Queued>,
    staging: Staging,
    cards_own: Vec<(usize, usize)>,
    filling: Vec<Fill>,
    ticket: u64,
    kept: Kept,
}

static FEED: Mutex<Feed> = Mutex::new(Feed {
    heap: None,
    queued: Vec::new(),
    staging: Staging::new("upload memory of the fed graphics heap", uploads_made),
    cards_own: Vec::new(),
    filling: Vec::new(),
    ticket: 0,
    kept: Kept::new(),
});

fn feed() -> std::sync::MutexGuard<'static, Feed> {
    FEED.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn sweep_uploads(now: u64) {
    if let Ok(mut feed) = FEED.try_lock() {
        feed.staging.sweep_idle(now);
    }
}

fn feed_counted(lock: crate::diag::lock_waits::Lock) -> std::sync::MutexGuard<'static, Feed> {
    crate::diag::lock_waits::lock(lock, &FEED)
}

static RANGE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

static QUEUED: AtomicBool = AtomicBool::new(false);

static COUNTS: [AtomicU64; 2 * EVENTS + 6] = [const { AtomicU64::new(0) }; 2 * EVENTS + 6];
const REFUSED: usize = 2 * EVENTS;
const DROPPED: usize = 2 * EVENTS + 2;
const FAULTED: usize = 2 * EVENTS + 4;
const HELD_US: usize = 2 * EVENTS + 5;

static FILLS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const FILLED_OUT: usize = 0;
const FILLED_MET: usize = 1;
const SEND_WAITED: usize = 2;
const FILL_HELD_NS: usize = 3;
const FILL_WAIT_NS: usize = 4;
const SLEPT: usize = 5;
const SLEPT_NS: usize = 6;

fn fill_count(at: usize, n: u64) {
    FILLS[at].fetch_add(n, Ordering::Relaxed);
}

pub(crate) fn fills() -> [u64; 7] {
    FILLS.each_ref().map(|c| c.swap(0, Ordering::Relaxed))
}

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

static MADE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn uploads_made(arena: bool, bytes: u64) {
    let i = usize::from(!arena);
    MADE[i].fetch_add(1, Ordering::Relaxed);
    MADE[2 + i].fetch_add(bytes, Ordering::Relaxed);
}

fn take(src: usize, dst: *mut u8, len: usize) {
    if crate::memory::safe_copy::copy_known(src as *const u8, dst, len) {
        return;
    }
    count(FAULTED, 1);
    let into = unsafe { std::slice::from_raw_parts_mut(dst, len) };
    if !crate::host::read_title(src as *const u8, into) {
        into.fill(0);
    }
}

impl Feed {
    fn queue(&mut self, start: usize, from: usize, to: usize, made: &mut Option<Made>, order: u64) -> Result<(), Want> {
        let len = (to - from) as u64;
        let Piece { buffer, offset, data, arena } = self.staging.cut_from(len, made)?;
        take(from, data, to - from);
        self.queued.push(Queued {
            buffer,
            offset,
            arena,
            at: (from - start) as u64,
            len,
            fill: None,
            cut: true,
            order,
        });
        QUEUED.store(true, Ordering::Release);
        Ok(())
    }

    fn queue_later(
        &mut self,
        (start, from, to): (usize, usize, usize),
        made: &mut Option<Made>,
        filler: &'static Filler,
        (ticket, order): (u64, u64),
    ) -> Result<*mut u8, Want> {
        let len = (to - from) as u64;
        let Piece { buffer, offset, data, arena } = self.staging.cut_from(len, made)?;
        self.queued.push(Queued {
            buffer,
            offset,
            arena,
            at: (from - start) as u64,
            len,
            fill: Some((filler, ticket)),
            cut: true,
            order,
        });
        self.filling.push(Fill { from, to, filler, ticket });
        QUEUED.store(true, Ordering::Release);
        Ok(data)
    }
}

const LATER_MOST: usize = 8;

fn no_upload_memory() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::warn!("the fed graphics heap: no upload memory; a range did not go up (said once)"));
}

pub(crate) fn fill(shadow: &Arc<Shadow>) -> bool {
    let (start, len) = shadow.span();
    let (start, end) = (start as usize, (start + len) as usize);
    let mut made: Option<Made> = None;
    loop {
        let mut feed = feed();
        if feed.heap.is_some() {
            drop(feed);
            drop(made);
            return false;
        }
        let order = if lanes::on() { lanes::LANES.ticket() } else { 0 };
        if let Err(want) = feed.queue(start, start, end, &mut made, order) {
            drop(feed);
            drop(made.take());
            match want.make() {
                Some(m) => {
                    made = Some(m);
                    continue;
                }
                None => {
                    no_upload_memory();
                    return false;
                }
            }
        }
        feed.heap = Some(Heap { start, end, shadow: shadow.clone() });
        let _ = FED.set(shadow.clone());
        RANGE[0].store(start as u64, Ordering::Release);
        RANGE[1].store(end as u64, Ordering::Release);
        drop(feed);
        drop(made);
        tracing::info!(
            "the title's graphics heap {start:#x}+{len:#x}: one buffer in the card's memory, fed from title memory at the \
             title's announcements through the copy queue; nothing compared, nothing fetched back, no guards"
        );
        return true;
    }
}

pub(crate) fn holding(start: u64, len: u64) -> Option<Arc<Shadow>> {
    holds(start, len).then(|| feed().heap.as_ref().map(|h| h.shadow.clone())).flatten()
}

pub(crate) fn holds(at: u64, len: u64) -> bool {
    let end = RANGE[1].load(Ordering::Acquire);
    end != 0 && at >= RANGE[0].load(Ordering::Acquire) && at.saturating_add(len) <= end
}

static FED: OnceLock<Arc<Shadow>> = OnceLock::new();

pub(crate) fn copy_holding(at: u64, len: u64) -> Option<&'static Arc<Shadow>> {
    if !holds(at, len) {
        return None;
    }
    FED.get()
}

pub(crate) fn card_buffer() -> Option<(ID3D12Resource, u64, u64)> {
    let feed = feed();
    let heap = feed.heap.as_ref()?;
    Some((heap.shadow.buffer.clone(), heap.start as u64, (heap.end - heap.start) as u64))
}

struct Outside<'a> {
    at: usize,
    to: usize,
    skip: std::slice::Iter<'a, (usize, usize)>,
}

impl<'a> Outside<'a> {
    fn new(from: usize, to: usize, skip: &'a [(usize, usize)]) -> Self {
        let first = skip.partition_point(|&(_, b)| b <= from);
        Outside { at: from, to, skip: skip[first..].iter() }
    }
}

impl Iterator for Outside<'_> {
    type Item = (usize, usize);

    fn next(&mut self) -> Option<(usize, usize)> {
        while self.at < self.to {
            match self.skip.next() {
                Some(&(a, b)) if a < self.to => {
                    let piece = (self.at, a);
                    self.at = self.at.max(b);
                    if piece.0 < piece.1 {
                        return Some(piece);
                    }
                }
                _ => {
                    let piece = (self.at, self.to);
                    self.at = self.to;
                    return Some(piece);
                }
            }
        }
        None
    }
}

pub fn written(address: usize, len: usize, event: Event) {
    if len == 0 || !on() {
        return;
    }
    let end = address.saturating_add(len);
    let (start, stop) = (RANGE[0].load(Ordering::Acquire) as usize, RANGE[1].load(Ordering::Acquire) as usize);
    if stop != 0 && (address >= stop || end <= start) {
        return;
    }
    let _census = super::census_paths::scope(super::census_paths::Caller::Announcement);
    let lanes = lanes::on();
    if lanes && stop != 0 && lanes::written((start, address.max(start), end.min(stop)), event) {
        return;
    }
    let mut at = address;
    let mut made: Option<Made> = None;
    let mut refused = false;
    let filler = fill_out().then(|| FILLER.with(|f| *f));
    loop {
        let mut later: [(usize, *mut u8, usize); LATER_MOST] = [(0, std::ptr::null_mut(), 0); LATER_MOST];
        let mut laters = 0;
        let asked = std::time::Instant::now();
        let mut feed = feed_counted(crate::diag::lock_waits::Lock::FeedAnnounce);
        let held = std::time::Instant::now();
        fill_count(FILL_WAIT_NS, (held - asked).as_nanos() as u64);
        let Some(heap) = &feed.heap else {
            drop(feed);
            drop(made);
            count(DROPPED, 1);
            count(DROPPED + 1, len as u64);
            return;
        };
        let (start, from, to) = (heap.start, at.max(heap.start), end.min(heap.end));
        let mut wanted: Option<(Want, usize)> = None;
        if from < to {
            let ticket = filler.map(|f| {
                feed.filling.retain(|g| g.filler.filling(g.ticket));
                feed.ticket += 1;
                f.ticket.store(feed.ticket, Ordering::Release);
                feed.ticket
            });
            let cards_own = std::mem::take(&mut feed.cards_own);
            let mut kept = 0;
            for (a, b) in Outside::new(from, to, &cards_own) {
                let (small, first) = if lanes { (false, Ok(())) } else { feed.coalesce((start, a, b), &mut made, &cards_own) };
                let order = if lanes { lanes::LANES.ticket() } else { 0 };
                let queued = match (filler, ticket) {
                    _ if small || first.is_err() => first,
                    (Some(f), Some(t)) if laters < LATER_MOST && !meets_filling(&feed.filling, a, b) => {
                        feed.queue_later((start, a, b), &mut made, f, (t, order)).map(|data| {
                            later[laters] = (a, data, b - a);
                            laters += 1;
                            fill_count(FILLED_OUT, 1);
                        })
                    }
                    (Some(_), Some(_)) => {
                        let met = feed.filling.iter().filter(|g| g.from < b && a < g.to).copied().collect::<Vec<Fill>>();
                        if wait_every(&met) {
                            fill_count(FILLED_MET, 1);
                        }
                        feed.queue(start, a, b, &mut made, order)
                    }
                    _ => feed.queue(start, a, b, &mut made, order),
                };
                match queued {
                    Ok(()) => {
                        kept += b - a;
                        count(2 * event as usize, 1);
                        count(2 * event as usize + 1, (b - a) as u64);
                    }
                    Err(want) => {
                        wanted = Some((want, a));
                        break;
                    }
                }
            }
            feed.cards_own = cards_own;
            let passed = wanted.as_ref().map_or(to, |w| w.1) - from;
            if kept < passed {
                if !refused {
                    count(REFUSED, 1);
                    refused = true;
                }
                count(REFUSED + 1, (passed - kept) as u64);
            }
        }
        drop(feed);
        let held = held.elapsed();
        count(HELD_US, held.as_micros() as u64);
        fill_count(FILL_HELD_NS, held.as_nanos() as u64);
        if let Some(f) = filler {
            for &(src, data, len) in &later[..laters] {
                take(src, data, len);
            }
            if laters > 0 {
                std::sync::atomic::fence(Ordering::SeqCst);
            }
            f.done();
        }
        drop(made.take());
        let Some((want, a)) = wanted else { return };
        match want.make() {
            Some(m) => made = Some(m),
            None => {
                no_upload_memory();
                return;
            }
        }
        at = a;
    }
}

pub(crate) fn layer_wrote(at: usize, len: usize) {
    let (start, end) = (RANGE[0].load(Ordering::Acquire) as usize, RANGE[1].load(Ordering::Acquire) as usize);
    if end != 0 && at < end && at.saturating_add(len) > start {
        written(at, len, Event::Layer);
    }
}

pub fn cards_own(ranges: &[(usize, usize)]) {
    let mut own: Vec<(usize, usize)> = ranges.iter().copied().filter(|&(a, b)| a < b).collect();
    own.sort_unstable();
    let mut joined: Vec<(usize, usize)> = Vec::with_capacity(own.len());
    for (a, b) in own {
        match joined.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => joined.push((a, b)),
        }
    }
    let lanes = lanes::on();
    if lanes {
        lanes::LANES.own_begin(&joined);
    }
    {
        let mut feed = feed();
        card_written::PUBLISHED.publish(&feed.cards_own, &joined);
        feed.cards_own = joined;
    }
    if lanes {
        lanes::LANES.own_end();
    }
}

pub(crate) fn card_may_have_written(at: u64, len: u64) -> bool {
    card_written::PUBLISHED.may_hold(at, len)
}

pub fn flipped() {
    #[cfg(feature = "diagnostics")]
    crate::diag::pass_recorder::flip();
}

pub(crate) fn line(frames: f64) {
    if lanes::on() {
        lanes::fold();
    }
    let c: [u64; 2 * EVENTS + 6] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    if !made() {
        return;
    }
    let n = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / 1e6 / frames;
    let e = |event: Event| (n(c[2 * event as usize]), mb(c[2 * event as usize + 1]));
    let [w, f, r, k, t, m, p, i, l] = [
        Event::WriteBack,
        Event::Flip,
        Event::TransientRelease,
        Event::TransientKick,
        Event::TransientRetired,
        Event::Material,
        Event::RecordPool,
        Event::InstanceLists,
        Event::Layer,
    ]
    .map(e);
    tracing::debug!(
        "the fed graphics heap per frame: copies queued (MB) at cache write-backs {:.1} ({:.2}), the frame heaps' flip \
         {:.1} ({:.2}), transient releases {:.1} ({:.2}), transient kicks {:.1} ({:.2}), retired transient pages still held at an \
         enqueue {:.1} ({:.2}), the material constants {:.1} \
         ({:.2}), the record pool {:.1} ({:.2}), views' instance lists {:.1} ({:.2}), writes of ours {:.1} ({:.2}); ranges refused in the card's own \
         memory {:.2} ({:.3} MB), dropped before \
         the card buffer was made {:.2} ({:.3} MB); the feed's lock held by announcements {:.0} microseconds; reads of \
         title memory that faulted {:.2}",
        w.0,
        w.1,
        f.0,
        f.1,
        r.0,
        r.1,
        k.0,
        k.1,
        t.0,
        t.1,
        m.0,
        m.1,
        p.0,
        p.1,
        i.0,
        i.1,
        l.0,
        l.1,
        n(c[REFUSED]),
        mb(c[REFUSED + 1]),
        n(c[DROPPED]),
        mb(c[DROPPED + 1]),
        n(c[HELD_US]),
        n(c[FAULTED]),
    );
    lie_line(frames);
}

static LIE: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
const LIE_NEAR: u64 = 64;
const LIE_CLOSE: u64 = 4096;

fn lie(queued: &[Queued]) {
    let mut order: Vec<&Queued> = queued.iter().collect();
    order.sort_unstable_by_key(|q| q.at);
    let mut counts = [0u64; 10];
    (counts[0], counts[1]) = (1, order.len() as u64);
    let mut reach: Option<&Queued> = None;
    for q in order {
        if let Some(r) = reach {
            let end = r.at + r.len;
            match q.at.checked_sub(end) {
                None => counts[2] += 1,
                Some(0) => {
                    counts[3] += 1;
                    counts[4] += u64::from(q.buffer == r.buffer && q.offset == r.offset + r.len);
                }
                Some(gap) if gap <= LIE_NEAR => (counts[5], counts[6]) = (counts[5] + 1, counts[6] + gap),
                Some(gap) if gap <= LIE_CLOSE => (counts[7], counts[8]) = (counts[7] + 1, counts[8] + gap),
                Some(_) => counts[9] += 1,
            }
            if q.at + q.len <= end {
                continue;
            }
        }
        reach = Some(q);
    }
    for (sum, n) in LIE.iter().zip(counts) {
        sum.fetch_add(n, Ordering::Relaxed);
    }
}

fn lie_line(frames: f64) {
    let c = LIE.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
    if c[0] == 0.0 {
        return;
    }
    tracing::info!(
        "the fed graphics heap's copies by where they lie (KELVAROQ_CARD_TIMES), per frame: {:.1} sends of {:.1} copies; sorted by where they go in their send, each against the furthest byte those before it reach: {:.1} begin          before it, {:.1} at it ({:.1} of them with their upload pieces touching too), {:.1} within {LIE_NEAR} bytes          behind it ({:.0} bytes between), {:.1} within {LIE_CLOSE} ({:.1} KB between), {:.1} further; the first of          each send and those further make {:.1} blocks",
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
        c[7],
        c[8] / 1e3,
        c[9],
        c[0] + c[9],
    );
}

pub(crate) fn queued() -> bool {
    QUEUED.load(Ordering::Acquire)
}

pub(crate) fn send(host: &crate::host::Host, number: u64) {
    let gathered = if lanes::on() { lanes::gather(number) } else { gather(number) };
    let Some((mut queued, buffer)) = gathered else { return };
    if queued.is_empty() {
        room::give_gathered(queued);
        return;
    }
    let mut waited = 0;
    for q in &queued {
        if let Some((filler, ticket)) = q.fill {
            waited += u64::from(filler.wait(ticket));
        }
    }
    fill_count(SEND_WAITED, waited);
    if crate::diag::card_time::times() {
        lie(&queued);
    }
    if crate::host::copy_pieces() {
        let mut copies: Vec<CopyLent<'_>> = room::copies();
        copies.extend(queued.iter().map(|q| CopyLent {
            class: CopyClass::Heap,
            to: &buffer,
            from: &q.buffer,
            offset: q.offset,
            at: q.at,
            len: q.len,
        }));
        host.copy_send_lent(number, &copies);
        room::give_copies(copies);
    } else {
        let copies: Vec<CopyUp> = queued
            .iter()
            .map(|q| CopyUp {
                class: CopyClass::Heap,
                to: buffer.clone(),
                from: q.buffer.clone(),
                offset: q.offset,
                at: q.at,
                len: q.len,
            })
            .collect();
        host.copy_send(number, &copies);
    }
    for q in queued.drain(..) {
        if q.arena.is_none() && q.cut {
            crate::host::retire(q.buffer);
        }
    }
    room::give_gathered(queued);
}

fn gather(number: u64) -> Option<(Vec<Queued>, ID3D12Resource)> {
    let mut made: Option<Made> = None;
    let spare = room::gathered();
    let gathered = {
        let mut feed = coalesce::locked_for_send(&mut made);
        QUEUED.store(!feed.kept.is_empty(), Ordering::Release);
        let queued = std::mem::replace(&mut feed.queued, spare);
        for q in queued.iter().filter(|q| q.cut) {
            feed.staging.taken(q.arena, number);
        }
        feed.heap.as_ref().map(|heap| (queued, heap.shadow.buffer.clone()))
    };
    drop(made);
    gathered
}
