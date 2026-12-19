// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::copy_plan::{Piece, Place, Planner};
use super::fence_state::{self, Reach};
use super::submit::FINISHED;

pub(super) mod batch;
pub(super) mod recorded;
mod prepare;

type PooledCopyList = (u64, Option<crate::submission::allocators::Lease>, batch::List);
static COPY_LIST_POOL: Mutex<Vec<PooledCopyList>> = Mutex::new(Vec::new());

fn pool_copy_list(number: u64, lease: crate::submission::allocators::Lease, list: batch::List) {
    lease.closed();
    COPY_LIST_POOL.lock().unwrap_or_else(|e| e.into_inner()).push((number, Some(lease), list));
}

pub(crate) fn feed_scatter() -> bool {
    if arc::copy_lists() {
        return false;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = scatter_wanted(std::env::var_os("KELVAROQ_FEED_SCATTER").as_deref());
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "the fed heap's sends: written by the card, one dispatch per upload buffer on a compute queue of ours \
             (KELVAROQ_FEED_SCATTER), else copies on the copy queue"
        );
        on
    })
}

fn scatter_wanted(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

struct ScatterSlot {
    number: u64,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    table: Option<ID3D12Resource>,
    mapped: *mut super::scatter::Row,
    rows: usize,
}

unsafe impl Send for ScatterSlot {}

struct ScatterQueue {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    pass: super::scatter::Scatter,
    sent: std::sync::atomic::AtomicU64,
    pending: std::sync::atomic::AtomicBool,
    waited: Mutex<[u64; 2]>,
    behind: Mutex<[u64; 2]>,
    pool: Mutex<Vec<ScatterSlot>>,
    scratch: Mutex<Vec<Vec<super::scatter::Row>>>,
}

static SCATTER: OnceLock<Option<ScatterQueue>> = OnceLock::new();

pub(super) fn scatter_progress() -> Option<(u64, u64)> {
    let queue = SCATTER.get()?.as_ref()?;
    let sent = queue.sent.load(Ordering::Acquire);
    Some((unsafe { queue.fence.GetCompletedValue() }, sent))
}

pub(super) fn scatter_raw() -> Option<(usize, usize)> {
    let queue = SCATTER.get()?.as_ref()?;
    Some((queue.queue.as_raw() as usize, queue.fence.as_raw() as usize))
}

fn scatter_queue(device: &ID3D12Device) -> Option<&'static ScatterQueue> {
    SCATTER
        .get_or_init(|| {
            let made = unsafe {
                (|| -> windows::core::Result<ScatterQueue> {
                    let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                        Type: D3D12_COMMAND_LIST_TYPE_COMPUTE,
                        ..Default::default()
                    })?;
                    let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
                    let pass = super::scatter::Scatter::make(device)?;
                    Ok(ScatterQueue {
                        queue,
                        fence,
                        pass,
                        sent: std::sync::atomic::AtomicU64::new(0),
                        pending: std::sync::atomic::AtomicBool::new(false),
                        waited: Mutex::new([0; 2]),
                        behind: Mutex::new([0; 2]),
                        pool: Mutex::new(Vec::new()),
                        scratch: Mutex::new(Vec::new()),
                    })
                })()
            };
            match made {
                Ok(q) => {
                    crate::host::name(&q.queue, || "the fed heap's scatter queue".into());
                    tracing::info!(target: "kelvaroq_gpu::host", "the fed heap's sends: the scatter queue is made");
                    Some(q)
                }
                Err(e) => {
                    tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "the fed heap's sends: no scatter queue, the copy queue sends them");
                    None
                }
            }
        })
        .as_ref()
}

pub(super) fn scatter_drain() -> bool {
    let Some(Some(s)) = SCATTER.get() else { return true };
    super::issue::drain(super::issue::Why::Exit);
    if s.pending.swap(false, Ordering::Relaxed) {
        let value = s.sent.load(Ordering::Acquire) + 1;
        if unsafe { s.queue.Signal(&s.fence, value) }.is_err() {
            return false;
        }
        s.sent.store(value, Ordering::Release);
    }
    unsafe { s.fence.SetEventOnCompletion(s.sent.load(Ordering::Acquire), HANDLE::default()) }.is_ok()
}

static COPY_SIGNAL_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static COPY_ORDER_EDGES: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

static COPIES_BEHIND: Mutex<[u64; 2]> = Mutex::new([0; 2]);

static WRITER_WAITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

static COPY_QUEUE_COUNTERS: [std::sync::atomic::AtomicU64; 2 * CLASS_COUNT + 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2 * CLASS_COUNT + 2];
const LIST_COUNTER: usize = 2 * CLASS_COUNT;
const SIGNAL_COUNTER: usize = 2 * CLASS_COUNT + 1;

#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum CopyClass {
    Heap = 0,
    Object = 1,
    Taken = 2,
    Pieces = 3,
}

const CLASS_COUNT: usize = 4;

pub(crate) struct CopyUp {
    pub(crate) class: CopyClass,
    pub(crate) to: ID3D12Resource,
    pub(crate) from: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) at: u64,
    pub(crate) len: u64,
}

pub(crate) struct CopyLent<'a> {
    pub(crate) class: CopyClass,
    pub(crate) to: &'a ID3D12Resource,
    pub(crate) from: &'a ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) at: u64,
    pub(crate) len: u64,
}

impl CopyUp {
    pub(crate) fn lent(&self) -> CopyLent<'_> {
        CopyLent {
            class: self.class,
            to: &self.to,
            from: &self.from,
            offset: self.offset,
            at: self.at,
            len: self.len,
        }
    }
}

pub(crate) fn copy_pieces() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_COPY_PIECES").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "copy queue: each send cut into pieces that share no byte, in one list (KELVAROQ_COPY_PIECES=0: runs of \
             whole copies, one list each, as before)"
        );
        on
    })
}

#[derive(Default)]
struct Plan {
    planner: Planner,
    places: Vec<Place>,
    pieces: Vec<Piece>,
}

static PLAN: Mutex<Plan> =
    Mutex::new(Plan { planner: Planner::new(), places: Vec::new(), pieces: Vec::new() });

static SENDS: [std::sync::atomic::AtomicU64; 7] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 7];

static EXECUTES: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];

static LAST_EXECUTE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) struct ExecuteTimed(std::time::Instant);

impl Drop for ExecuteTimed {
    fn drop(&mut self) {
        let us = self.0.elapsed().as_micros() as u64;
        EXECUTES[0].fetch_add(1, Ordering::Relaxed);
        EXECUTES[1].fetch_add(us, Ordering::Relaxed);
        EXECUTES[2].fetch_max(us, Ordering::Relaxed);
        LAST_EXECUTE.store(us, Ordering::Relaxed);
    }
}

pub(crate) fn execute_timed() -> ExecuteTimed {
    ExecuteTimed(std::time::Instant::now())
}

pub(crate) fn presenting() {
    EXECUTES[3].fetch_add(LAST_EXECUTE.swap(0, Ordering::Relaxed), Ordering::Relaxed);
    EXECUTES[4].fetch_add(1, Ordering::Relaxed);
}

struct Summed {
    since: Option<std::time::Instant>,
    frames: f64,
    preparing: f64,
    sends: [u64; 7],
    executes: [u64; 5],
    fills: [u64; 7],
}

static SUMMED: Mutex<Summed> = Mutex::new(Summed {
    since: None,
    frames: 0.0,
    preparing: 0.0,
    sends: [0; 7],
    executes: [0; 5],
    fills: [0; 7],
});

pub(crate) fn submission_line(frames: f64, preparing: f64) {
    let mut s = SUMMED.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    let since = *s.since.get_or_insert(now);
    s.frames += frames;
    s.preparing += preparing * frames;
    for (sum, c) in s.sends.iter_mut().zip(&SENDS) {
        *sum += c.swap(0, Ordering::Relaxed);
    }
    for (i, c) in EXECUTES.iter().enumerate() {
        let v = c.swap(0, Ordering::Relaxed);
        s.executes[i] = if i == 2 { s.executes[i].max(v) } else { s.executes[i] + v };
    }
    for (sum, v) in s.fills.iter_mut().zip(crate::memory::fed_heap::fills()) {
        *sum += v;
    }
    if now - since < std::time::Duration::from_secs(5) || s.frames < 1.0 {
        return;
    }
    let f = s.frames;
    let [sends, asked, recorded, lists, bytes, plan_us, record_us] = s.sends.map(|v| v as f64 / f);
    let [out, met, waited, held_ns, wait_ns, slept, slept_ns] = s.fills.map(|v| v as f64 / f);
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the submitting thread per frame over {f:.0} frames: the title's ExecuteCommandLists {:.1} calls, {:.2} ms in them          (the longest {:.2} ms, the last before a present {:.2} ms), {:.2} ms preparing; the copy queue: {sends:.1} sends of          {asked:.0} copies, {recorded:.0} copies recorded in {lists:.1} lists, {:.2} MB, {:.3} ms planning, {:.3} ms recording          and sending ({}); the fed heap's announcements: {out:.0} ranges taken outside the lock, {met:.1} under it after one          they met, {waited:.1} copies a send waited for, the lock held {:.3} ms and waited for {:.3} ms ({}), {slept:.2} waits for an announcing thread still taking its bytes that slept, {:.3} ms asleep ({})",
        s.executes[0] as f64 / f,
        s.executes[1] as f64 / 1e3 / f,
        s.executes[2] as f64 / 1e3,
        s.executes[3] as f64 / 1e3 / s.executes[4].max(1) as f64,
        s.preparing / f,
        bytes / 1e6,
        plan_us / 1e3,
        record_us / 1e3,
        if !copy_pieces() {
            "runs, KELVAROQ_COPY_PIECES=0"
        } else if feed_scatter() {
            "pieces in one list; the fed heap's written by the card, KELVAROQ_FEED_SCATTER"
        } else {
            "pieces in one list"
        },
        held_ns / 1e6,
        wait_ns / 1e6,
        if crate::memory::fed_heap::fill_out() { "taken outside" } else { "all under the lock, KELVAROQ_FEED_FILL_OUT=0" },
        slept_ns / 1e6,
        if crate::memory::fed_heap::fill_sleep() { "they sleep" } else { "they yield, KELVAROQ_FEED_FILL_SLEEP=0" },
    );
    batch::line(f, s.executes[1] as f64 / 1e3 / f);
    crate::submission::record_workers::log(f);
    super::issue::line(f);
    crate::diag::submit_zones::log_stage_times(f);
    *s = Summed {
        since: Some(now),
        frames: 0.0,
        preparing: 0.0,
        sends: [0; 7],
        executes: [0; 5],
        fills: [0; 7],
    };
}

fn sent_counts(
    asked: usize,
    recorded: usize,
    lists: usize,
    bytes: u64,
    plan: std::time::Duration,
    record: std::time::Duration,
) {
    let counts = [
        1,
        asked as u64,
        recorded as u64,
        lists as u64,
        bytes,
        plan.as_micros() as u64,
        record.as_micros() as u64,
    ];
    for (sum, v) in SENDS.iter().zip(counts) {
        sum.fetch_add(v, Ordering::Relaxed);
    }
}

pub(crate) fn copy_line(frames: f64) {
    let writers = WRITER_WAITS.swap(0, Ordering::Relaxed);
    if writers > 0 {
        tracing::debug!(
            target: "kelvaroq_gpu::host",
            "the copy queue per frame: {:.2} waits for flights of the host queues whose copies on the card write a \
             buffer it writes",
            writers as f64 / frames
        );
    }
    let c: [u64; 2 * CLASS_COUNT + 2] = std::array::from_fn(|i| COPY_QUEUE_COUNTERS[i].swap(0, Ordering::Relaxed));
    let waits = COPY_ORDER_EDGES.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    if c.iter().all(|&v| v == 0) && waits == [0, 0] {
        return;
    }
    let n = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / 1e6 / frames;
    let class = |k: CopyClass| (n(c[2 * k as usize]), mb(c[2 * k as usize + 1]));
    let [h, o, t, w] = [CopyClass::Heap, CopyClass::Object, CopyClass::Taken, CopyClass::Pieces].map(class);
    tracing::debug!(
        target: "kelvaroq_gpu::host",
        "the copy queue per frame: copies sent (MB) of the fed graphics heap {:.1} ({:.2}), of buffer objects {:.1} \
         ({:.2}), of taken buffers {:.1} ({:.2}), of pieces {:.1} ({:.2}); {:.1} lists, {:.1} fence \
         signals; host submissions put behind it {:.1}, of them {:.1} it had not reached",
        h.0,
        h.1,
        o.0,
        o.1,
        t.0,
        t.1,
        w.0,
        w.1,
        n(c[LIST_COUNTER]),
        n(c[SIGNAL_COUNTER]),
        n(waits[0]),
        n(waits[1]),
    );
}

impl Host {
    fn open_copy_list(&self) -> Option<(crate::submission::allocators::Lease, batch::List)> {
        let finished = FINISHED.load(Ordering::Acquire);
        let (kept, leases) = {
            let mut pool = COPY_LIST_POOL.lock().unwrap_or_else(|e| e.into_inner());
            let leases = crate::submission::retire::finished_leases(&mut pool[..], finished, |(n, lease, _)| (*n, lease));
            (pool.iter().position(|(n, ..)| *n <= finished).map(|i| pool.swap_remove(i).2), leases)
        };
        if !leases.is_empty() {
            crate::submission::retire::later(move || drop(leases));
        }
        let list = match kept {
            Some(list) => list,
            None => batch::List::new(
                self.closed_list(crate::submission::allocators::COPY)?,
                self.batch_copies,
            ),
        };
        match crate::diag::submit_zones::time_engine_call(|| {
            crate::submission::allocators::open(crate::submission::allocators::COPY, &list.raw)
        }) {
            Ok(lease) => Some((lease, list)),
            Err(e) => {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "copy queue: no list");
                None
            }
        }
    }

    pub(crate) fn copy_send(&self, number: u64, copies: &[CopyUp]) {
        if copies.is_empty() {
            return;
        }
        if copy_pieces() {
            if let [only] = copies {
                return self.copy_send_lent(number, &[only.lent()]);
            }
            let lent: Vec<CopyLent<'_>> = copies.iter().map(CopyUp::lent).collect();
            self.copy_send_lent(number, &lent);
        } else {
            self.copy_send_runs(number, copies);
        }
    }

    pub(crate) fn copy_send_lent(&self, number: u64, copies: &[CopyLent<'_>]) {
        let _zone = kelvaroq_tracy::zone!("copy_send: pieces");
        if copies.is_empty() {
            return;
        }
        let began = std::time::Instant::now();
        let scatter = (feed_scatter()
            && copies.iter().all(|c| matches!(c.class, CopyClass::Heap) && c.to.as_raw() == copies[0].to.as_raw()))
        .then(|| scatter_queue(&self.device))
        .flatten();
        let into = copies.iter().map(|c| c.to.as_raw() as usize);
        match scatter {
            Some(s) => self.behind_writers(&s.queue, &s.behind, into),
            None => self.copies_behind_writers(into),
        }
        let sent = if super::ahead::available()
            && prepare::eligible(copies)
            && let Some(credit) = super::ahead::try_reserve()
        {
            prepare::enqueue(credit, number, copies, scatter);
            true
        } else {
            let mut plan = PLAN.lock().unwrap_or_else(|e| e.into_inner());
            self.plan_copies(number, copies, scatter, &mut plan, began)
        };
        if sent {
            match scatter {
                Some(s) => s.pending.store(true, Ordering::Relaxed),
                None => COPY_SIGNAL_PENDING.store(true, Ordering::Relaxed),
            }
        }
    }

    fn plan_copies(
        &self,
        number: u64,
        copies: &[CopyLent<'_>],
        scatter: Option<&ScatterQueue>,
        plan: &mut Plan,
        began: std::time::Instant,
    ) -> bool {
        let Plan { planner, places, pieces } = plan;
        places.clear();
        places.extend(copies.iter().map(|c| Place {
            to: c.to.as_raw() as usize,
            at: c.at,
            from: c.from.as_raw() as usize,
            offset: c.offset,
            len: c.len,
        }));
        planner.plan(places, pieces);
        let planned = std::time::Instant::now();
        if pieces.is_empty() {
            sent_counts(copies.len(), 0, 0, 0, planned - began, std::time::Duration::ZERO);
            return false;
        }
        if let Some(s) = scatter {
            let bytes = self.scatter_send(s, number, copies, pieces);
            COPY_QUEUE_COUNTERS[2 * CopyClass::Heap as usize].fetch_add(pieces.len() as u64, Ordering::Relaxed);
            COPY_QUEUE_COUNTERS[2 * CopyClass::Heap as usize + 1].fetch_add(bytes, Ordering::Relaxed);
            sent_counts(copies.len(), pieces.len(), 1, bytes, planned - began, planned.elapsed());
            return true;
        }
        let send = recorded::Copies::of(copies, pieces);
        super::issue::record(self, super::issue::Call::Copies { number, send });
        let mut bytes = 0;
        for piece in pieces.iter() {
            let class = copies[piece.copy as usize].class as usize;
            COPY_QUEUE_COUNTERS[2 * class].fetch_add(1, Ordering::Relaxed);
            COPY_QUEUE_COUNTERS[2 * class + 1].fetch_add(piece.len, Ordering::Relaxed);
            bytes += piece.len;
        }
        COPY_QUEUE_COUNTERS[LIST_COUNTER].fetch_add(1, Ordering::Relaxed);
        sent_counts(copies.len(), pieces.len(), 1, bytes, planned - began, planned.elapsed());
        true
    }

    pub(super) fn copies_now(&self, number: u64, send: recorded::Copies) {
        self.send_copy_list(number, |list| unsafe { send.record(list) });
    }

    fn send_copy_list(&self, number: u64, record: impl FnOnce(&batch::List) -> batch::Counts) {
        let began = std::time::Instant::now();
        let Some((lease, list)) = self.open_copy_list() else {
            fail(format_args!("no list for the copy queue"));
        };
        let (closed, counts) = crate::diag::submit_zones::time_engine_call(|| {
            let counts = record(&list);
            let closed = unsafe { list.raw.Close() }.and_then(|()| list.raw.cast());
            (closed, counts)
        });
        let closed = closed.unwrap_or_else(|e| {
            fail(format_args!("copies could not be sent on the copy queue ({e})"))
        });
        list.recorded(counts, began.elapsed());
        super::issue::put(
            self,
            super::issue::Call::One {
                on: self.copy_queue.clone(),
                list: closed,
                gate: "a send to the copy queue",
            },
        );
        pool_copy_list(number, lease, list);
    }

    fn copy_send_runs(&self, number: u64, copies: &[CopyUp]) {
        let _zone = kelvaroq_tracy::zone!("copy_send");
        let began = std::time::Instant::now();
        self.copies_behind_writers(copies.iter().map(|c| c.to.as_raw() as usize));
        let places: Vec<(usize, u64, u64)> = copies.iter().map(|c| (c.to.as_raw() as usize, c.at, c.len)).collect();
        let runs = super::copy_plan::runs(&places);
        let planned = std::time::Instant::now();
        let (mut recorded, mut bytes) = (0, 0);
        for run in &runs {
            self.send_copy_list(number, |list| unsafe {
                if list.legacy() {
                    for copy in run.iter().map(|&i| &copies[i]) {
                        list.raw.CopyBufferRegion(&copy.to, copy.at, &copy.from, copy.offset, copy.len);
                    }
                    batch::Counts::for_regions(run.len())
                } else {
                    recorded::Copies::run(copies, run).record(list)
                }
            });
            for copy in run.iter().map(|&i| &copies[i]) {
                COPY_QUEUE_COUNTERS[2 * copy.class as usize].fetch_add(1, Ordering::Relaxed);
                COPY_QUEUE_COUNTERS[2 * copy.class as usize + 1].fetch_add(copy.len, Ordering::Relaxed);
                bytes += copy.len;
            }
            recorded += run.len();
            COPY_QUEUE_COUNTERS[LIST_COUNTER].fetch_add(1, Ordering::Relaxed);
            COPY_SIGNAL_PENDING.store(true, Ordering::Relaxed);
        }
        sent_counts(copies.len(), recorded, runs.len(), bytes, planned - began, planned.elapsed());
    }

    fn copies_behind_writers(&self, into: impl Iterator<Item = usize>) {
        self.behind_writers(&self.copy_queue, &COPIES_BEHIND, into);
    }

    fn behind_writers(&self, target: &ID3D12CommandQueue, behind: &Mutex<[u64; 2]>, mut into: impl Iterator<Item = usize>) {
        // The scatter queue and single-resource uploads have just one target.
        // Keep that target inline, even for a long list of copies into it.
        let Some(first) = into.next() else { return };
        let mut others: Vec<_> = into.filter(|&b| b != first).collect();
        others.sort_unstable();
        others.dedup();
        for queue in [crate::submission::queue::host_queues::GRAPHICS, crate::submission::queue::host_queues::COMPUTE] {
            let newest = self.flights(queue, 0, |flights, _| {
                flights
                    .iter()
                    .filter(|(_, touch)| {
                        touch.is_some_and(|t| t.copied_into.iter().any(|b| *b == first || others.binary_search(b).is_ok()))
                    })
                    .map(|&(fence, _)| fence)
                    .max()
            });
            let Some(Some(value)) = newest else { continue };
            let mut behind = behind.lock().unwrap_or_else(|e| e.into_inner());
            if value <= behind[queue] {
                continue;
            }
            behind[queue] = value;
            match self.reach(&self.fences[queue], value) {
                Reach::Reached => continue,
                Reach::Running => {}
                Reach::Lost => {
                    drop(behind);
                    fence_state::stop("the copy queue's order after a host queue");
                }
            }
            super::issue::wait(self, target, &self.fences[queue], value, "the copy queue could not be told to wait for a host queue");
            WRITER_WAITS.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn scatter_send(&self, s: &ScatterQueue, number: u64, copies: &[CopyLent<'_>], pieces: &[Piece]) -> u64 {
        use super::scatter::rows;
        let mut sources: Vec<usize> = Vec::new();
        let mut scratch = s.scratch.lock().unwrap_or_else(|e| e.into_inner());
        scratch.iter_mut().for_each(Vec::clear);
        let mut bytes = 0;
        let mut last = usize::MAX;
        for piece in pieces {
            let c = &copies[piece.copy as usize];
            let from = c.from.as_raw() as usize;
            let k = if last < sources.len() && copies[sources[last]].from.as_raw() as usize == from {
                last
            } else {
                match sources.iter().position(|&i| copies[i].from.as_raw() as usize == from) {
                    Some(k) => k,
                    None => {
                        sources.push(piece.copy as usize);
                        sources.len() - 1
                    }
                }
            };
            last = k;
            if scratch.len() <= k {
                scratch.resize_with(k + 1, Vec::new);
            }
            if !rows(c.at + piece.skip, c.offset + piece.skip, piece.len, &mut scratch[k]) {
                fail(format_args!("the fed heap's send: a piece past 4 GiB of its buffer"));
            }
            bytes += piece.len;
        }
        let send = recorded::Scatter {
            to: copies[0].to.clone(),
            sources: sources.iter().map(|&i| copies[i].from.clone()).collect(),
            rows: std::mem::take(&mut *scratch),
        };
        drop(scratch);
        super::issue::record(self, super::issue::Call::Scatter { number, send });
        COPY_QUEUE_COUNTERS[LIST_COUNTER].fetch_add(1, Ordering::Relaxed);
        bytes
    }

    pub(super) fn scatter_now(&self, number: u64, send: recorded::Scatter) {
        let Some(Some(s)) = SCATTER.get() else {
            fail(format_args!("the fed heap's send has no scatter queue"));
        };
        let count = send.count();
        let finished = FINISHED.load(Ordering::Acquire);
        let kept = {
            let mut pool = s.pool.lock().unwrap_or_else(|e| e.into_inner());
            pool.iter().position(|slot| slot.number <= finished).map(|i| pool.swap_remove(i))
        };
        let sent = unsafe {
            crate::diag::submit_zones::time_engine_call(|| -> windows::core::Result<(ScatterSlot, ID3D12CommandList)> {
                let mut slot = match kept {
                    Some(slot) => {
                        crate::submission::retire::timed(|| slot.allocator.Reset())?;
                        slot.list.Reset(&slot.allocator, None)?;
                        slot
                    }
                    None => {
                        let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
                        let list: ID3D12GraphicsCommandList =
                            self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, None)?;
                        ScatterSlot { number, allocator, list, table: None, mapped: std::ptr::null_mut(), rows: 0 }
                    }
                };
                if slot.rows < count {
                    let rows_made = count.next_power_of_two().max(1 << 16);
                    let bytes = (rows_made * size_of::<super::scatter::Row>()) as u64;
                    let Some((table, data)) = self.upload_buffer(crate::memory::host_pools::Pool::Upload, bytes) else {
                        return Err(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY));
                    };
                    crate::host::name(&table, || "the fed heap's scatter table".into());
                    (slot.table, slot.mapped, slot.rows) = (Some(table), data.cast(), rows_made);
                }
                let Some(table) = &slot.table else {
                    return Err(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY));
                };
                let mut at = 0;
                let mut groups: Vec<(&ID3D12Resource, u32, u32)> = Vec::with_capacity(send.sources.len());
                for (source, r) in send.sources.iter().zip(&send.rows) {
                    std::ptr::copy_nonoverlapping(r.as_ptr(), slot.mapped.add(at), r.len());
                    groups.push((source, at as u32, r.len() as u32));
                    at += r.len();
                }
                s.pass.record(&slot.list, &send.to, table.GetGPUVirtualAddress(), &groups);
                slot.list.Close()?;
                let closed: ID3D12CommandList = slot.list.cast()?;
                slot.number = number;
                Ok((slot, closed))
            })
        };
        match sent {
            Ok((slot, closed)) => {
                super::issue::put(self, super::issue::Call::One { on: s.queue.clone(), list: closed, gate: "a send to the scatter queue" });
                s.pool.lock().unwrap_or_else(|e| e.into_inner()).push(slot);
            }
            Err(e) => fail(format_args!("the fed heap's send could not go to the scatter queue ({e})")),
        }
        let mut scratch = s.scratch.lock().unwrap_or_else(|e| e.into_inner());
        if scratch.is_empty() {
            *scratch = send.rows;
        }
    }

    pub(super) fn behind_copies(&self, queue: usize) {
        self.behind_scatter(queue);
        if COPY_SIGNAL_PENDING.swap(false, Ordering::Relaxed) {
            let value = self.copy_sent.load(Ordering::Acquire) + 1;
            if let Err(e) = super::issue::signal(&self.copy_queue, &self.copy_fence, value, "the copy queue's fence could not be signalled") {
                fail(format_args!("the copy queue's fence could not be signalled ({e})"));
            }
            self.copy_sent.store(value, Ordering::Release);
            COPY_QUEUE_COUNTERS[SIGNAL_COUNTER].fetch_add(1, Ordering::Relaxed);
        }
        let value = self.copy_sent.load(Ordering::Acquire);
        let mut waited = self.copy_waited.lock().unwrap_or_else(|e| e.into_inner());
        if value <= waited[queue] {
            return;
        }
        waited[queue] = value;
        COPY_ORDER_EDGES[0].fetch_add(1, Ordering::Relaxed);
        match self.reach(&self.copy_fence, value) {
            Reach::Reached => return,
            Reach::Running => {}
            Reach::Lost => {
                drop(waited);
                fence_state::stop("a host queue's order after the copy queue");
            }
        }
        super::issue::wait(self, &self.queues[queue], &self.copy_fence, value, "a host queue could not be told to wait for the copy queue");
        COPY_ORDER_EDGES[1].fetch_add(1, Ordering::Relaxed);
        crate::diag::card_time::behind(queue, crate::diag::card_time::WAIT_ON_COPY_QUEUE);
    }

    fn behind_scatter(&self, queue: usize) {
        let Some(Some(s)) = SCATTER.get() else { return };
        if s.pending.swap(false, Ordering::Relaxed) {
            let value = s.sent.load(Ordering::Acquire) + 1;
            if let Err(e) = super::issue::signal(&s.queue, &s.fence, value, "the scatter queue's fence could not be signalled") {
                fail(format_args!("the scatter queue's fence could not be signalled ({e})"));
            }
            s.sent.store(value, Ordering::Release);
        }
        let value = s.sent.load(Ordering::Acquire);
        let mut waited = s.waited.lock().unwrap_or_else(|e| e.into_inner());
        if value <= waited[queue] {
            return;
        }
        waited[queue] = value;
        match self.reach(&s.fence, value) {
            Reach::Reached => return,
            Reach::Running => {}
            Reach::Lost => {
                drop(waited);
                fence_state::stop("a host queue's order after the scatter queue");
            }
        }
        super::issue::wait(self, &self.queues[queue], &s.fence, value, "a host queue could not be told to wait for the scatter queue");
        crate::diag::card_time::behind(queue, crate::diag::card_time::WAIT_ON_COPY_QUEUE);
    }

    pub(super) fn pieces_send(&self, number: u64) {
        let _zone = kelvaroq_tracy::zone!("pieces_send");
        let copies = crate::memory::streamed::card_pieces::take();
        if copies.is_empty() {
            return;
        }
        crate::memory::sparse::send(self);
        self.copies_behind_tiles();
        self.copy_send(number, &copies);
        let signal = self.copy_sent.load(Ordering::Acquire) + 1;
        crate::memory::sparse::copied(copies.iter().map(|c| &c.to), signal);
        crate::memory::streamed::card_pieces::sent(&copies);
        for c in copies {
            retire(c.from);
            retire(c.to);
        }
    }

    pub(crate) fn tiles_behind_copies(&self, value: u64) {
        if value == 0 {
            return;
        }
        let graphics = crate::submission::queue::host_queues::GRAPHICS;
        if value > self.copy_sent.load(Ordering::Acquire) && COPY_SIGNAL_PENDING.swap(false, Ordering::Relaxed) {
            let next = self.copy_sent.load(Ordering::Acquire) + 1;
            if let Err(e) = super::issue::signal(&self.copy_queue, &self.copy_fence, next, "the copy queue's fence could not be signalled") {
                fail(format_args!("the copy queue's fence could not be signalled ({e})"));
            }
            self.copy_sent.store(next, Ordering::Release);
            COPY_QUEUE_COUNTERS[SIGNAL_COUNTER].fetch_add(1, Ordering::Relaxed);
        }
        let value = value.min(self.copy_sent.load(Ordering::Acquire));
        let mut waited = self.copy_waited.lock().unwrap_or_else(|e| e.into_inner());
        if value <= waited[graphics] {
            return;
        }
        waited[graphics] = value;
        match self.reach(&self.copy_fence, value) {
            Reach::Reached => return,
            Reach::Running => {}
            Reach::Lost => {
                drop(waited);
                fence_state::stop("the tile mappings' order after the copy queue");
            }
        }
        super::issue::wait(self, &self.queues[graphics], &self.copy_fence, value, "the graphics queue could not be told to wait for the copy queue");
        crate::diag::card_time::behind(graphics, crate::diag::card_time::WAIT_ON_COPY_QUEUE);
    }

    fn copies_behind_tiles(&self) {
        let value = self.tiles_sent.load(Ordering::Relaxed);
        if value <= self.tiles_waited.load(Ordering::Relaxed) {
            return;
        }
        self.tiles_waited.store(value, Ordering::Relaxed);
        match self.reach(&self.tiles_fence, value) {
            Reach::Reached => return,
            Reach::Running => {}
            Reach::Lost => fence_state::stop("the copy queue's order after the tile mappings"),
        }
        super::issue::wait(self, &self.copy_queue, &self.tiles_fence, value, "the copy queue could not be told to wait for the tile mappings");
        crate::memory::streamed::card_pieces::copies_waited();
    }
}
