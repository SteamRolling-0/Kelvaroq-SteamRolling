// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod ahead;
mod fifo;

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

const MOST: usize = 4096;

fn spin() -> std::time::Duration {
    static SPIN: OnceLock<std::time::Duration> = OnceLock::new();
    *SPIN.get_or_init(|| spin_from(std::env::var("KELVAROQ_SUBMIT_THREAD_SPIN_US").ok().as_deref()))
}

fn spin_from(value: Option<&str>) -> std::time::Duration {
    let us = value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(15).min(1_000);
    std::time::Duration::from_micros(us)
}

pub(crate) fn on() -> bool {
    if arc::inline_batches() {
        return false;
    }
    #[cfg(test)]
    match FORCED.load(Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = asked(std::env::var_os("KELVAROQ_SUBMIT_THREAD").as_deref());
        let timed = crate::diag::card_time::on();
        let on = asked && !timed;
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            asked,
            spin_us = spin().as_micros() as u64,
            "submissions: the calls of the title's submissions to the card's queues are made on a thread of their own, \
             in order, everything they read prepared before on the title's thread (KELVAROQ_SUBMIT_THREAD=0: on the \
             title's thread, as before; off while lists take the card's times)"
        );
        on
    })
}

fn asked(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

pub(crate) fn records() -> bool {
    #[cfg(test)]
    match FORCED_RECORD.load(Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked(std::env::var_os("KELVAROQ_SUBMIT_THREAD_RECORD").as_deref());
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "submissions: the lists of the copy queue's and the scatter queue's sends are recorded on the thread of the \
             card's calls when the sends go there (KELVAROQ_SUBMIT_THREAD_RECORD=0: recorded on the title's thread, \
             only sent there)"
        );
        on
    })
}

#[cfg(test)]
pub(super) static FORCED_RECORD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(test)]
pub(super) static FORCED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(test)]
pub(super) static SLOW_US: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static SECTIONS: Cell<u32> = const { Cell::new(0) };
    static RUNNER: Cell<bool> = const { Cell::new(false) };
}

static LINE: fifo::Line<Call> = fifo::Line::new(MOST);

pub(super) struct Section {
    open: bool,
}

impl Section {
    pub(super) fn enter(wanted: bool, why: Why) -> Section {
        if wanted && on() && !RUNNER.get() {
            started();
            SECTIONS.set(SECTIONS.get() + 1);
            Section { open: true }
        } else {
            if !lining() {
                drain(why);
            }
            Section { open: false }
        }
    }
}

impl Drop for Section {
    fn drop(&mut self) {
        if self.open {
            SECTIONS.set(SECTIONS.get().saturating_sub(1));
        }
    }
}

pub(super) fn lining() -> bool {
    SECTIONS.get() > 0 && !RUNNER.get()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    Present = 0,
    Submission = 1,
    ReadNow = 2,
    Own = 3,
    Relay = 4,
    Exit = 5,
    Call = 6,
    Unlined = 7,
}

const WHYS: usize = 8;

static DRAINS: [[AtomicU64; 2]; WHYS] = [const { [const { AtomicU64::new(0) }; 2] }; WHYS];

pub(super) fn drain(why: Why) {
    if RUNNER.get() {
        return;
    }
    if let Some(waited) = LINE.drain() {
        let slot = &DRAINS[why as usize];
        slot[0].fetch_add(1, Ordering::Relaxed);
        slot[1].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    }
}

pub(super) fn unlined_call() {
    if lining() {
        UNLINED.fetch_add(1, Ordering::Relaxed);
        drain(Why::Unlined);
    }
}

static UNLINED: AtomicU64 = AtomicU64::new(0);

pub(super) enum Call {
    Prepare(ahead::Job),
    Lists { origin: super::frame_time::Origin, queue: usize, lists: Vec<Option<ID3D12CommandList>> },
    One { on: ID3D12CommandQueue, list: ID3D12CommandList, gate: &'static str },
    Signal { on: ID3D12CommandQueue, fence: ID3D12Fence, value: u64, failed: &'static str },
    Wait { on: ID3D12CommandQueue, fence: ID3D12Fence, value: u64, failed: &'static str },
    ClockWait { queue: usize, value: u64 },
    CardSent(usize),
    Tiles(Box<dyn FnOnce(&ID3D12CommandQueue) + Send>),
    Detile(Box<crate::textures::events::Detile>),
    Copies { number: u64, send: super::copy_queue::recorded::Copies },
    Scatter { number: u64, send: super::copy_queue::recorded::Scatter },
}

unsafe impl Send for Call {}

impl Call {
    fn run(self, host: &Host) {
        #[cfg(test)]
        journal::note(&self);
        match self {
            Call::Prepare(job) => job.run(host),
            Call::Lists { origin, queue, lists } => {
                unsafe { host.execute_lists_now(origin, queue, &lists) }
            }
            Call::One { on, list, gate } => {
                fence_state::send_gate(gate);
                let one = [Some(list)];
                let copy = (on.as_raw() == host.copy_queue.as_raw()).then(std::time::Instant::now);
                crate::host::queue_lock::serial(|| unsafe { on.ExecuteCommandLists(&one) });
                if let Some(start) = copy {
                    super::copy_queue::batch::submitted(start.elapsed());
                }
            }
            Call::Signal { on, fence, value, failed } => {
                if let Err(e) = unsafe { on.Signal(&fence, value) } {
                    fail(format_args!("{failed} ({e})"));
                }
                super::queue_trail::signal(host, &on, &fence, value);
            }
            Call::Wait { on, fence, value, failed } => {
                if let Err(e) = unsafe { on.Wait(&fence, value) } {
                    fail(format_args!("{failed} ({e})"));
                }
                super::queue_trail::wait(host, &on, &fence, value);
            }
            Call::ClockWait { queue, value } => host.clock_wait(queue, value),
            Call::CardSent(queue) => host.card_sent_now(queue),
            Call::Detile(job) => job.run(),
            Call::Tiles(send) => {
                crate::diag::submit_zones::time_engine_call(|| send(&host.queues[crate::submission::queue::host_queues::GRAPHICS]));
            }
            Call::Copies { number, send } => host.copies_now(number, send),
            Call::Scatter { number, send } => host.scatter_now(number, send),
        }
    }
}

pub(super) fn put(host: &Host, call: Call) {
    if lining() {
        line_up(call);
    } else {
        drain(Why::Call);
        call.run(host);
    }
}

pub(super) fn record(host: &Host, call: Call) {
    if lining() && records() {
        line_up(call);
    } else {
        call.run(host);
    }
}

pub(super) fn signal(on: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64, failed: &'static str) -> windows::core::Result<()> {
    if lining() {
        line_up(Call::Signal { on: on.clone(), fence: fence.clone(), value, failed });
        return Ok(());
    }
    drain(Why::Call);
    #[cfg(test)]
    journal::note(&Call::Signal { on: on.clone(), fence: fence.clone(), value, failed });
    let signalled = unsafe { on.Signal(fence, value) };
    if signalled.is_ok()
        && let Some(host) = super::made()
    {
        super::queue_trail::signal(host, on, fence, value);
    }
    signalled
}

pub(super) fn wait(host: &Host, on: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64, failed: &'static str) {
    put(host, Call::Wait { on: on.clone(), fence: fence.clone(), value, failed });
}

fn line_up(call: Call) {
    started();
    let waited = LINE.put(call);
    LINED.fetch_add(1, Ordering::Relaxed);
    if !waited.is_zero() {
        ahead::pressure(waited);
        ROOM[0].fetch_add(1, Ordering::Relaxed);
        ROOM[1].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    }
}

static LINED: AtomicU64 = AtomicU64::new(0);
static RUNS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static ROOM: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn started() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("kelvaroq-card-calls".into()).spawn(run_line) {
            fail(format_args!("no thread to make the submissions' calls to the card's queues: {e}"));
        }
    });
}

fn run_line() {
    RUNNER.set(true);
    frame_thread();
    let _priority = super::landing::priority::enter();
    let mut batch: Vec<(Call, std::time::Instant)> = Vec::with_capacity(64);
    loop {
        LINE.take(&mut batch, spin());
        let Some(host) = host() else {
            fail(format_args!("the submissions' calls to the card's queues have no device"));
        };
        let began = std::time::Instant::now();
        let n = batch.len();
        let (mut lag, mut longest) = (0u64, 0u64);
        for (call, at) in batch.drain(..) {
            let waited = began.saturating_duration_since(at).as_micros() as u64;
            lag += waited;
            longest = longest.max(waited);
            #[cfg(test)]
            std::thread::sleep(std::time::Duration::from_micros(SLOW_US.load(Ordering::Relaxed)));
            if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call.run(host))) {
                let what = panic
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                fail(format_args!("a call to the card's queues failed on their thread: {what}"));
            }
        }
        RUNS[0].fetch_add(1, Ordering::Relaxed);
        RUNS[1].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
        RUNS[2].fetch_add(lag, Ordering::Relaxed);
        RUNS[3].fetch_max(longest, Ordering::Relaxed);
        LINE.ran(n);
    }
}

pub(super) fn call_counts() -> (u64, u64) {
    (LINE.done_count(), LINE.put_count())
}

pub(crate) fn line(frames: f64) {
    let lined = LINED.swap(0, Ordering::Relaxed);
    let runs = RUNS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let room = ROOM.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let drains: [[u64; 2]; WHYS] = std::array::from_fn(|w| DRAINS[w].each_ref().map(|c| c.swap(0, Ordering::Relaxed)));
    let unlined = UNLINED.swap(0, Ordering::Relaxed);
    let deepest = LINE.deepest();
    ahead::line(frames.max(1.0), runs[1], deepest, room[1]);
    if lined == 0 && unlined == 0 && drains.iter().all(|d| d[0] == 0) {
        return;
    }
    let f = frames.max(1.0);
    let per = |v: u64| v as f64 / f;
    let ms = |v: u64| v as f64 / 1e3 / f;
    let d = |w: Why| (per(drains[w as usize][0]), ms(drains[w as usize][1]));
    let (present, submission, read_now, own, relay, exit, call) =
        (d(Why::Present), d(Why::Submission), d(Why::ReadNow), d(Why::Own), d(Why::Relay), d(Why::Exit), d(Why::Call));
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "the card's calls on a thread of their own (KELVAROQ_SUBMIT_THREAD) per frame over {f:.0} frames: {:.1} calls \
         lined, run in {:.1} batches, the thread busy {:.3} ms, a call run {:.3} ms after its lining on average \
         (longest {:.3} ms), the line {deepest} deep at most; drains that waited (ms): at the present {:.2} ({:.3}), \
         submissions calling the queues {:.2} ({:.3}), mip read backs {:.2} ({:.3}), own lists {:.2} ({:.3}), the \
         landing's fetches {:.2} ({:.3}), the exit {:.2} ({:.3}), other calls {:.2} ({:.3}); waits for room {:.2} \
         ({:.3}); calls made outside the line by a lining thread {:.2} (must be 0)",
        per(lined),
        per(runs[0]),
        ms(runs[1]),
        if lined > 0 { runs[2] as f64 / 1e3 / lined as f64 } else { 0.0 },
        runs[3] as f64 / 1e3,
        present.0,
        present.1,
        submission.0,
        submission.1,
        read_now.0,
        read_now.1,
        own.0,
        own.1,
        relay.0,
        relay.1,
        exit.0,
        exit.1,
        call.0,
        call.1,
        per(room[0]),
        ms(room[1]),
        per(unlined),
    );
}

#[test]
fn optional_detiling_fits_the_scatter_call_budget() {
    let payload = size_of::<super::copy_queue::recorded::Scatter>() + size_of::<u64>();
    assert!(size_of::<Call>() <= payload + size_of::<usize>());
}
