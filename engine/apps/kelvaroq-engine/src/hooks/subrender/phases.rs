// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod schedule;

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kelvaroq_game::mips::GuestCall;
use kelvaroq_game::subrender::PhaseQueue;
use schedule::{
    Ahead, CallSite, DURATION_SLOTS, HEAVY_US, Layout, MOST_SLOTS, Order, Phase, Queued,
    RAISE_FROM, Raise, Ring, Take, ThreadPriority,
};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE,
    PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority,
};

struct Bound {
    base: usize,
    queue_lock: extern "system" fn(usize) -> usize,
    set_event: extern "system" fn(usize) -> usize,
    run_task: extern "system" fn(usize, usize, usize) -> u64,
    ring: usize,
    ring_len: usize,
    ring_write: usize,
    ring_read: usize,
    ring_count: usize,
    layout: Layout,
    lighting: usize,
    rt_bvh: (usize, u32),
    weights: &'static [(usize, u32)],
    weights_by_id: &'static [(usize, u32, u32)],
    threads: u32,
    raise: bool,
    placed: Instant,
}

impl Bound {
    unsafe fn ring(&self) -> Ring<'static> {
        unsafe {
            Ring {
                slots: std::slice::from_raw_parts_mut(self.ring as *mut usize, self.ring_len),
                read: (self.ring_read as *const u32).read_volatile() as usize,
                write: (self.ring_write as *const u32).read_volatile() as usize,
                count: (self.ring_count as *const u32).read_volatile() as usize,
            }
        }
    }

    unsafe fn queued(&self, task: usize) -> Queued {
        let weigh = |rva: usize, id: u32| self.weight(rva, id);
        unsafe { schedule::queued(task, &self.layout, self.base, weigh) }
    }

    fn weight(&self, rva: usize, id: u32) -> u32 {
        let slot = schedule::duration_slot(&DURATION_KEYS, schedule::duration_key(rva, id), false);
        let measured = slot.map_or(0, |slot| DURATIONS[slot].load(Ordering::Relaxed));
        let starting = || schedule::starting_weight(rva, id, self.weights_by_id, self.weights);
        schedule::weight(measured, starting)
    }
}

static BOUND: OnceLock<Bound> = OnceLock::new();

fn bound() -> &'static Bound {
    BOUND
        .get()
        .expect("the build is bound before any call is redirected")
}

static ORDERING: AtomicBool = AtomicBool::new(false);

static DURATION_KEYS: [AtomicU64; DURATION_SLOTS] = [const { AtomicU64::new(0) }; DURATION_SLOTS];
static DURATIONS: [AtomicU32; DURATION_SLOTS] = [const { AtomicU32::new(0) }; DURATION_SLOTS];

static AHEAD: Ahead = Ahead::new();

thread_local! {
    static RUNS_AHEAD: Cell<bool> = const { Cell::new(false) };
}

const MOST_HELD: usize = 16;
static HELD: [AtomicUsize; MOST_HELD] = [const { AtomicUsize::new(0) }; MOST_HELD];
static HELD_LEN: AtomicUsize = AtomicUsize::new(0);

static WAVES: AtomicU64 = AtomicU64::new(0);
static PUT_AHEAD: AtomicU64 = AtomicU64::new(0);
static PICKED: AtomicU64 = AtomicU64::new(0);
static PICKED_OVER_WAITING: AtomicU64 = AtomicU64::new(0);
static RAISES: AtomicU64 = AtomicU64::new(0);
static RAISE_FAILURES: AtomicU64 = AtomicU64::new(0);
static RESTORE_FAILURES: AtomicU64 = AtomicU64::new(0);

const LINE_EVERY: Duration = Duration::from_secs(10);
static NEXT_LINE_US: AtomicU64 = AtomicU64::new(LINE_EVERY.as_micros() as u64);

struct CurrentThread;

impl ThreadPriority for CurrentThread {
    fn get(&mut self) -> i32 {
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    fn set(&mut self, priority: i32) -> bool {
        unsafe { SetThreadPriority(GetCurrentThread(), priority) != 0 }
    }
}

extern "system" fn run_task(task: usize, context: usize, async_context: usize) -> u64 {
    let b = bound();
    let phase = if task == 0 {
        None
    } else {
        unsafe { schedule::phase_of(task, &b.layout) }
    };
    let critical = phase.is_some_and(|p| schedule::critical(&p, b.base, b.lighting, b.rt_bvh));
    let raised = if b.raise && critical {
        schedule::raise(&mut CurrentThread, schedule::RAISED)
    } else {
        Raise::Kept
    };
    match raised {
        Raise::From(_) => RAISES.fetch_add(1, Ordering::Relaxed),
        Raise::Failed => RAISE_FAILURES.fetch_add(1, Ordering::Relaxed),
        Raise::Kept => 0,
    };
    let started = Instant::now();
    let result = (b.run_task)(task, context, async_context);
    let took = started.elapsed();
    if let Raise::From(_) = raised {
        put_back(raised);
    }
    if let Some(phase) = phase {
        record(b, phase, took);
    }
    if RUNS_AHEAD.replace(false) {
        AHEAD.finished();
    }
    log_if_due(b);
    result
}

fn put_back(raised: Raise) {
    let error = unsafe { GetLastError() };
    if !schedule::restore(&mut CurrentThread, raised) {
        RESTORE_FAILURES.fetch_add(1, Ordering::Relaxed);
    }
    unsafe { SetLastError(error) };
}

fn record(b: &Bound, phase: Phase, took: Duration) {
    let key = schedule::duration_key(phase.function.wrapping_sub(b.base), phase.id);
    let Some(slot) = schedule::duration_slot(&DURATION_KEYS, key, true) else {
        return;
    };
    let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
    let last = DURATIONS[slot].load(Ordering::Relaxed);
    DURATIONS[slot].store(schedule::smoothed(last, micros), Ordering::Relaxed);
}

extern "system" fn hold_wake(event: usize) -> usize {
    let b = bound();
    let held = HELD_LEN.load(Ordering::Relaxed);
    if !ORDERING.load(Ordering::Acquire) || held >= MOST_HELD {
        return (b.set_event)(event);
    }
    HELD[held].store(event, Ordering::Relaxed);
    HELD_LEN.store(held + 1, Ordering::Release);
    1
}

pub(super) fn set_held_wakes() {
    let held = HELD_LEN.swap(0, Ordering::AcqRel);
    let Some(b) = BOUND.get().filter(|_| held > 0) else {
        return;
    };
    for slot in &HELD[..held.min(MOST_HELD)] {
        let event = slot.swap(0, Ordering::Relaxed);
        if event != 0 {
            (b.set_event)(event);
        }
    }
}

extern "system" fn wave_locked(mutex: usize) -> usize {
    let b = bound();
    let result = (b.queue_lock)(mutex);
    let woken = HELD_LEN.load(Ordering::Acquire);
    if ORDERING.load(Ordering::Acquire) && woken > 0 {
        unsafe { hand_out(b, woken) };
        set_held_wakes();
    }
    result
}

unsafe fn hand_out(b: &Bound, woken: usize) {
    WAVES.fetch_add(1, Ordering::Relaxed);
    let (ahead, pinned) = AHEAD.hand_out(woken, b.threads);
    if ahead == 0 {
        return;
    }
    let mut ring = unsafe { b.ring() };
    let queued = |task: usize| unsafe { b.queued(task) };
    if let Some(went) = schedule::reorder_wave(&mut ring, pinned, ahead, queued) {
        AHEAD.put_ahead(went);
        PUT_AHEAD.fetch_add(went as u64, Ordering::Relaxed);
    }
}

extern "system" fn pick_locked(mutex: usize) -> usize {
    let b = bound();
    let result = (b.queue_lock)(mutex);
    if ORDERING.load(Ordering::Acquire) {
        unsafe { take_head(b) };
    }
    result
}

unsafe fn take_head(b: &Bound) {
    let mut ring = unsafe { b.ring() };
    if ring.count == 0 || ring.task(0) == 0 {
        return;
    }
    match AHEAD.take(ring.count) {
        Take::Ahead => RUNS_AHEAD.set(true),
        Take::InOrder => {}
        Take::MayPick => {
            let queued = |task: usize| unsafe { b.queued(task) };
            if let Some(picked) = schedule::pick(&ring, queued) {
                schedule::bring_to_head(&mut ring, picked.place);
                AHEAD.picked();
                RUNS_AHEAD.set(true);
                PICKED.fetch_add(1, Ordering::Relaxed);
                let over_waiting = u64::from(picked.over_waiting);
                PICKED_OVER_WAITING.fetch_add(over_waiting, Ordering::Relaxed);
            }
        }
    }
}

fn log_if_due(b: &Bound) {
    let now = u64::try_from(b.placed.elapsed().as_micros()).unwrap_or(u64::MAX);
    let due = NEXT_LINE_US.load(Ordering::Relaxed);
    let next = now.saturating_add(LINE_EVERY.as_micros() as u64);
    if now < due
        || NEXT_LINE_US
            .compare_exchange(due, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    let mut longest: Vec<(u32, u64)> = DURATIONS
        .iter()
        .zip(&DURATION_KEYS)
        .map(|(us, key)| (us.load(Ordering::Relaxed), key.load(Ordering::Relaxed)))
        .filter(|&(us, key)| us > 0 && key != 0)
        .collect();
    longest.sort_unstable_by_key(|&(us, _)| std::cmp::Reverse(us));
    let phases: Vec<String> = longest
        .iter()
        .take(10)
        .map(|&(us, key)| {
            let (rva, id) = ((key >> 32) & 0x7FFF_FFFF, key & 0xFFFF_FFFF);
            format!("{id} (title+{rva:#x}) {:.2} ms", f64::from(us) / 1000.0)
        })
        .collect();
    let count = |c: &AtomicU64| c.load(Ordering::Relaxed);
    tracing::info!(
        "render phases: {} waves handed out, {} tasks put ahead there, {} picked by a thread back \
         for more ({} over a head that waits); {} critical phases raised above normal ({} failed, \
         {} not put back); longest smoothed: {}",
        count(&WAVES),
        count(&PUT_AHEAD),
        count(&PICKED),
        count(&PICKED_OVER_WAITING),
        count(&RAISES),
        count(&RAISE_FAILURES),
        count(&RESTORE_FAILURES),
        phases.join(", ")
    );
}

fn ring_in_place(base: usize, q: &PhaseQueue) -> Result<(), String> {
    let spans = [
        (q.ring, q.ring_len * 8),
        (q.ring_write, 4),
        (q.ring_read, 4),
        (q.ring_count, 4),
    ];
    for (rva, len) in spans {
        let at = base + rva;
        let mut info = std::mem::MaybeUninit::<MEMORY_BASIC_INFORMATION>::zeroed();
        let size = std::mem::size_of::<MEMORY_BASIC_INFORMATION>();
        let got = unsafe { VirtualQuery(at as *const _, info.as_mut_ptr(), size) };
        if got < size {
            return Err(format!("title+{rva:#x} cannot be queried"));
        }
        let info = unsafe { info.assume_init() };
        let writable =
            PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
        let fits = at + len <= info.BaseAddress as usize + info.RegionSize;
        let data = info.State == MEM_COMMIT
            && info.Type == MEM_IMAGE
            && info.AllocationBase as usize == base
            && info.Protect & writable != 0
            && info.Protect & PAGE_GUARD == 0;
        if !data || !fits {
            return Err(format!(
                "title+{rva:#x} is not in the image's writable data"
            ));
        }
        let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, len) };
        if bytes.iter().any(|&byte| byte != 0) {
            return Err(format!("title+{rva:#x} is not zero before the title runs"));
        }
    }
    Ok(())
}

fn place(base: usize, group: &[(CallSite, usize)]) -> Result<(), String> {
    let read = |site: &CallSite| unsafe { ((base + site.rva) as *const [u8; 5]).read_unaligned() };
    let redirect = |site: &CallSite, hook: usize| unsafe {
        kelvaroq_loader::call_site(base + site.rva, &site.bytes, hook)
    };
    let undo = |site: &CallSite| unsafe {
        let now = ((base + site.rva) as *const [u8; 5]).read_unaligned();
        kelvaroq_loader::patch(base + site.rva, &now, &site.bytes)
    };
    schedule::place_group(group, read, redirect, undo)
}

pub(super) fn install(
    q: &'static PhaseQueue,
    base: usize,
    threads: usize,
    detoured: impl FnOnce() -> bool,
) {
    let order = Order::read(std::env::var("KELVAROQ_PHASE_ORDER").ok().as_deref());
    let mut processors = None;
    let raise = schedule::raise_on(
        std::env::var("KELVAROQ_PHASE_BOOST").ok().as_deref(),
        || {
            let usable = kelvaroq_hle::platform::processors::usable();
            processors = Some(usable);
            usable
        },
    );
    let seen = processors.map_or_else(
        || "set by the switch".to_owned(),
        |n| format!("{n} usable processors"),
    );
    tracing::info!(
        "render phases: order {order:?} (KELVAROQ_PHASE_ORDER), critical phases raised above normal: \
         {raise} ({seen}; KELVAROQ_PHASE_BOOST, on by default from {RAISE_FROM})"
    );
    if order == Order::Guest && !raise {
        tracing::info!("render phases: the title's own order and priorities, nothing placed");
        return;
    }
    let site = |name: &'static str, call: GuestCall| CallSite {
        name,
        rva: call.rva,
        bytes: call.bytes,
    };
    let run = site("the task runner's call", q.run);
    let wave_lock = site("the wave's queue lock", q.wave_lock);
    let wake = site("the wake of a recording thread", q.wake);
    let pick_lock = site("a recording thread's queue lock", q.pick_lock);
    let callees = [
        (run, q.run_task),
        (wave_lock, q.queue_lock),
        (wake, q.set_event),
        (pick_lock, q.queue_lock),
    ];
    if let Some((s, callee)) = callees.iter().find(|(s, callee)| s.target() != *callee) {
        tracing::warn!(
            "render phases: {} at title+{:#x} lands on title+{:#x}, not +{callee:#x}; nothing placed",
            s.name,
            s.rva,
            s.target()
        );
        return;
    }
    if !q.ring_len.is_power_of_two() || q.ring_len > MOST_SLOTS {
        tracing::warn!(
            "render phases: a ring of {} slots is not one the hooks read; nothing placed",
            q.ring_len
        );
        return;
    }
    let (queue_lock, set_event, run_task_fn) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(base + q.queue_lock),
            std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(base + q.set_event),
            std::mem::transmute::<usize, extern "system" fn(usize, usize, usize) -> u64>(
                base + q.run_task,
            ),
        )
    };
    let bound = Bound {
        base,
        queue_lock,
        set_event,
        run_task: run_task_fn,
        ring: base + q.ring,
        ring_len: q.ring_len,
        ring_write: base + q.ring_write,
        ring_read: base + q.ring_read,
        ring_count: base + q.ring_count,
        layout: Layout {
            wait: q.phase_wait,
            function: q.phase_function,
            id: q.phase_id,
        },
        lighting: q.lighting,
        rt_bvh: q.rt_bvh,
        weights: q.weights,
        weights_by_id: q.weights_by_id,
        threads: threads as u32,
        raise,
        placed: Instant::now(),
    };
    if BOUND.set(bound).is_err() {
        tracing::warn!("render phases: already placed");
        return;
    }

    if let Err(why) = place(base, &[(run, run_task as *const () as usize)]) {
        tracing::warn!("render phases: {why}; nothing placed (no raise, no order, no durations)");
        return;
    }
    let ordering = if order == Order::Dynamic {
        let group = [
            (wave_lock, wave_locked as *const () as usize),
            (wake, hold_wake as *const () as usize),
            (pick_lock, pick_locked as *const () as usize),
        ];
        let placed = ring_in_place(base, q)
            .and_then(|()| {
                if detoured() {
                    Ok(())
                } else {
                    Err("the phases' start is not detoured".to_owned())
                }
            })
            .and_then(|()| place(base, &group));
        match placed {
            Ok(()) => {
                ORDERING.store(true, Ordering::Release);
                true
            }
            Err(why) => {
                tracing::warn!("render phases: {why}; the waves keep the title's order");
                false
            }
        }
    } else {
        false
    };
    tracing::info!(
        "render phases: the task runner's call redirected for {threads} recording threads (critical \
         phases raised: {raise}, durations measured); waves ordered: {ordering} (phases of {} ms or \
         more ahead, heaviest first, {} at most, two threads in the title's order)",
        f64::from(HEAVY_US) / 1000.0,
        schedule::MOST_AHEAD
    );
}
