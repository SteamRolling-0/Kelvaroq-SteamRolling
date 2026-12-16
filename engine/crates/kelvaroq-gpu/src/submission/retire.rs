// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Instant;

pub(crate) const JOBS_MOST: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Submitting = 0,
    Other = 1,
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = wanted(std::env::var("KELVAROQ_RETIRE_OFF_SUBMIT").ok().as_deref());
        tracing::info!(
            on,
            jobs = JOBS_MOST,
            allocators = crate::submission::allocators::DUE_MOST,
            "the retire of finished lists: allocator resets and the last references of pooled lists on a thread of \
             their own, off the threads that record and submit (KELVAROQ_RETIRE_OFF_SUBMIT)"
        );
        on
    })
}

fn wanted(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

thread_local! {
    static SUBMITTING: Cell<u32> = const { Cell::new(0) };
    static ON_THREAD: Cell<bool> = const { Cell::new(false) };
    static RUNNING_FOR: Cell<Origin> = const { Cell::new(Origin::Other) };
    static TIMING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) struct Submitting(std::marker::PhantomData<*const ()>);

pub(crate) fn submitting() -> Submitting {
    SUBMITTING.with(|d| d.set(d.get() + 1));
    Submitting(std::marker::PhantomData)
}

impl Drop for Submitting {
    fn drop(&mut self) {
        SUBMITTING.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

pub(crate) fn origin() -> Origin {
    if SUBMITTING.try_with(Cell::get).unwrap_or(0) > 0 {
        Origin::Submitting
    } else {
        Origin::Other
    }
}

fn on_thread() -> bool {
    ON_THREAD.try_with(Cell::get).unwrap_or(false)
}

pub(crate) fn hands_over() -> bool {
    on() && !on_thread() && started()
}

fn slot(on_thread: bool, origin: Origin) -> usize {
    usize::from(on_thread) * 2 + origin as usize
}

static SPENT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static DONE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static FELL_BACK: AtomicU64 = AtomicU64::new(0);
static TAKEN_BACK: AtomicU64 = AtomicU64::new(0);
static PENDING: AtomicUsize = AtomicUsize::new(0);
static PENDING_MOST: AtomicUsize = AtomicUsize::new(0);
static PENDING_WINDOW: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn timed<R>(work: impl FnOnce() -> R) -> R {
    if TIMING.try_with(|t| t.replace(true)).unwrap_or(true) {
        return work();
    }
    let at = if on_thread() {
        slot(true, RUNNING_FOR.with(Cell::get))
    } else {
        slot(false, origin())
    };
    let began = Instant::now();
    let made = work();
    SPENT[at].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    DONE[at].fetch_add(1, Relaxed);
    let _ = TIMING.try_with(|t| t.set(false));
    made
}

pub(crate) fn entered() {
    let now = PENDING.fetch_add(1, SeqCst) + 1;
    PENDING_MOST.fetch_max(now, Relaxed);
    PENDING_WINDOW.fetch_max(now, Relaxed);
}

pub(crate) fn left() {
    PENDING.fetch_sub(1, SeqCst);
}

pub(crate) fn fell_back() {
    FELL_BACK.fetch_add(1, Relaxed);
}

pub(crate) fn taken_back() {
    TAKEN_BACK.fetch_add(1, Relaxed);
}

type Job = (Origin, Box<dyn FnOnce() + Send>);

struct Jobs {
    queue: VecDeque<Job>,
    poked: bool,
}

static JOBS: Mutex<Jobs> = Mutex::new(Jobs {
    queue: VecDeque::new(),
    poked: false,
});
static READY: Condvar = Condvar::new();

fn jobs() -> std::sync::MutexGuard<'static, Jobs> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn later(job: impl FnOnce() + Send + 'static) {
    if !hands_over() {
        timed(job);
        return;
    }
    let job: Box<dyn FnOnce() + Send> = Box::new(job);
    let origin = origin();
    let mut waiting = jobs();
    if waiting.queue.len() >= JOBS_MOST {
        drop(waiting);
        fell_back();
        timed(job);
        return;
    }
    waiting.queue.push_back((origin, job));
    entered();
    waiting.poked = true;
    drop(waiting);
    READY.notify_one();
}

pub(crate) fn wake() {
    jobs().poked = true;
    READY.notify_one();
}

fn started() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| match std::thread::Builder::new().name("kelvaroq-retire".into()).spawn(run) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(error = %e, "the retire of finished lists: no thread, done in place");
            false
        }
    })
}

#[cfg(test)]
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn run() {
    ON_THREAD.with(|t| t.set(true));
    loop {
        {
            let mut waiting = jobs();
            while !waiting.poked && waiting.queue.is_empty() {
                waiting = READY.wait(waiting).unwrap_or_else(|e| e.into_inner());
            }
            waiting.poked = false;
        }
        #[cfg(test)]
        wait_while_held();
        loop {
            crate::submission::allocators::reset_due();
            let Some((origin, job)) = jobs().queue.pop_front() else {
                break;
            };
            run_for(origin, job);
            left();
        }
    }
}

pub(crate) fn run_for<R>(origin: Origin, work: impl FnOnce() -> R) -> R {
    RUNNING_FOR.with(|r| r.set(origin));
    timed(work)
}

pub(crate) fn finished_leases<E, L>(
    pool: &mut [E],
    finished: u64,
    mut entry: impl FnMut(&mut E) -> (u64, &mut Option<L>),
) -> Vec<L> {
    pool.iter_mut()
        .filter_map(|e| {
            let (number, lease) = entry(e);
            if number <= finished {
                lease.take()
            } else {
                None
            }
        })
        .collect()
}

struct Window {
    since: Option<Instant>,
    spent: [u64; 4],
    done: [u64; 4],
}

impl Window {
    const fn new() -> Self {
        Self {
            since: None,
            spent: [0; 4],
            done: [0; 4],
        }
    }

    fn next(&mut self) -> (f64, [f64; 4], [u64; 4]) {
        let now = Instant::now();
        let secs = self.since.map_or(0.0, |s| (now - s).as_secs_f64());
        let spent = SPENT.each_ref().map(|c| c.load(Relaxed));
        let done = DONE.each_ref().map(|c| c.load(Relaxed));
        let ms = std::array::from_fn(|i| spent[i].saturating_sub(self.spent[i]) as f64 / 1e6);
        let n = std::array::from_fn(|i| done[i].saturating_sub(self.done[i]));
        *self = Self {
            since: Some(now),
            spent,
            done,
        };
        (secs, ms, n)
    }
}

fn window_text(secs: f64, ms: [f64; 4], n: [u64; 4]) -> String {
    let at = |o: Origin| (slot(false, o), slot(true, o));
    let (sub_here, sub_there) = at(Origin::Submitting);
    let (other_here, other_there) = at(Origin::Other);
    if on() {
        format!(
            "over the last {secs:.1} s: in place inside submissions {:.2} ms ({}), handed over from them {:.2} ms ({}); \
             in place on other threads {:.2} ms ({}), handed over from them {:.2} ms ({})",
            ms[sub_here],
            n[sub_here],
            ms[sub_there],
            n[sub_there],
            ms[other_here],
            n[other_here],
            ms[other_there],
            n[other_there],
        )
    } else {
        format!(
            "over the last {secs:.1} s: inside submissions {:.2} ms ({}), on other threads {:.2} ms ({})",
            ms[sub_here], n[sub_here], ms[other_here], n[other_here],
        )
    }
}

pub(crate) fn said() -> String {
    static SEEN: Mutex<Window> = Mutex::new(Window::new());
    let (secs, ms, n) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).next();
    let mode = if on() {
        "off the submitting thread (KELVAROQ_RETIRE_OFF_SUBMIT)"
    } else {
        "on the threads that finish the lists (KELVAROQ_RETIRE_OFF_SUBMIT=0)"
    };
    format!(
        "{mode}, {}; waiting {} now, {} at most (bounds {JOBS_MOST} jobs, {} allocators); since the start done in \
         place for want of room {}, allocators taken back before their reset {}",
        window_text(secs, ms, n),
        PENDING.load(SeqCst),
        PENDING_MOST.load(Relaxed),
        crate::submission::allocators::DUE_MOST,
        FELL_BACK.load(Relaxed),
        TAKEN_BACK.load(Relaxed),
    )
}

pub(crate) fn log() {
    static SEEN: Mutex<Window> = Mutex::new(Window::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen
        .since
        .is_some_and(|s| s.elapsed() < std::time::Duration::from_secs(10))
    {
        return;
    }
    let first = seen.since.is_none();
    let (secs, ms, n) = seen.next();
    drop(seen);
    if first {
        return;
    }
    tracing::info!(
        "the retire of finished lists {}; waiting at most {} (bounds {JOBS_MOST} jobs, {} allocators); since the start \
         done in place for want of room {}, allocators taken back before their reset {}",
        window_text(secs, ms, n),
        PENDING_WINDOW.swap(0, Relaxed),
        crate::submission::allocators::DUE_MOST,
        FELL_BACK.load(Relaxed),
        TAKEN_BACK.load(Relaxed),
    );
}

#[cfg(test)]
fn wait_while_held() {
    while HELD.load(std::sync::atomic::Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[cfg(test)]
pub(crate) fn hold(held: bool) {
    HELD.store(held, std::sync::atomic::Ordering::Release);
    if !held {
        wake();
    }
}

#[cfg(test)]
pub(crate) fn settle() {
    let began = Instant::now();
    while PENDING.load(SeqCst) != 0 {
        assert!(
            began.elapsed() < std::time::Duration::from_secs(20),
            "the retire thread did not finish its work"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[cfg(test)]
pub(crate) fn fell_back_count() -> u64 {
    FELL_BACK.load(Relaxed)
}
