// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

mod holding;
mod present_wait;
pub(crate) mod host_queues;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::device::object::{self, E_INVALIDARG, HRESULT, Iid, Object, QUEUE, S_OK, Table, This, guid};
use crate::diag::load_stall;
use crate::textures::resource::PAGEABLE_IIDS;

const QUEUE_INTERFACES: [Iid; 4] = [
    guid(
        0x0ec870a6,
        0x5d7e,
        0x4c22,
        [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueueDesc {
    kind: u32,
    priority: i32,
    flags: u32,
    nodes: u32,
}

#[repr(C)]
struct Queue {
    object: Object,
    kind: u32,
    desc: QueueDesc,
    held: std::sync::Mutex<Vec<Held>>,
    blocked_head: load_stall::Head,
}
const _: () = assert!(std::mem::offset_of!(Queue, kind) == 0x10);

enum Held {
    Wait(crate::device::fence::Kept, u64),
    Value(crate::submission::list::ValueWait),
    Run(Vec<crate::submission::list::Detached>, Vec<usize>, [u64; 2]),
    Signal(crate::device::fence::Kept, u64),
}

static HOLDING_QUEUES: holding::Holding = holding::Holding::new();

static RELEASE_PASS: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy)]
pub(crate) enum Releaser {
    Queue = 0,
    Present = 1,
    Fence = 2,
    Helper = 3,
    Watcher = 4,
}

static RELEASE_CONTENTION: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn lock_release_pass(by: Releaser) -> std::sync::MutexGuard<'static, ()> {
    let waiting = std::time::Instant::now();
    let one = lock(&RELEASE_PASS);
    RELEASE_CONTENTION[by as usize].fetch_add(waiting.elapsed().as_micros() as u64, Ordering::Relaxed);
    one
}

pub(crate) fn release_waited() -> [u64; 5] {
    RELEASE_CONTENTION.each_ref().map(|w| w.swap(0, Ordering::Relaxed))
}

static VALUE_STALL: (std::sync::Mutex<bool>, std::sync::Condvar) =
    (std::sync::Mutex::new(false), std::sync::Condvar::new());

const VALUE_POLL_PERIOD: std::time::Duration = std::time::Duration::from_micros(100);

fn poll_value_stall() {
    crate::host::frame_thread();
    loop {
        {
            let mut stands = lock(&VALUE_STALL.0);
            while !*stands {
                let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
                stands = VALUE_STALL.1.wait(stands).unwrap_or_else(|e| e.into_inner());
            }
        }
        std::thread::sleep(VALUE_POLL_PERIOD);
        let met = HOLDING_QUEUES.try_lock().is_some_and(|waiting| {
            waiting.iter().any(|&q| {
                let held = unsafe { &(*(q as *const Queue)).held };
                held.try_lock().is_ok_and(|held| matches!(held.first(), Some(Held::Value(wait)) if wait.met()))
            })
        });
        if met {
            static SEEN: AtomicU64 = AtomicU64::new(0);
            let seen = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
            if seen <= 4 || seen.is_power_of_two() {
                tracing::debug!(
                    times = seen,
                    "queues: a memory value a queue stood at was stored with no call behind it; the queues are looked at"
                );
            }
            release_held(false, Releaser::Watcher);
        }
    }
}

fn set_value_stall(stands: bool) {
    let mut now = lock(&VALUE_STALL.0);
    if *now == stands {
        return;
    }
    *now = stands;
    drop(now);
    if stands {
        static POLLER_STARTED: std::sync::Once = std::sync::Once::new();
        POLLER_STARTED.call_once(|| {
            if let Err(e) = std::thread::Builder::new().name("kelvaroq-value-wait".into()).spawn(poll_value_stall) {
                tracing::warn!(error = %e, "queues: no thread to watch the memory values they wait for");
            }
        });
        VALUE_STALL.1.notify_one();
    }
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn submit_in_parts(this: This, lists: &[This]) {
    let Some(host) = crate::host::host() else {
        return;
    };
    let first = if lock(&queue(this).held).is_empty() {
        lists
            .iter()
            .position(|&l| crate::submission::list::cut_list(l))
            .unwrap_or(lists.len())
    } else {
        0
    };
    #[cfg(feature = "diagnostics")]
    crate::diag::capture::op(this as usize, || {
        let named: Vec<String> = lists
            .iter()
            .map(|&l| match crate::submission::list::host_list(l) {
                Some(h) => format!("{:#x}", std::ptr::from_ref(h) as usize),
                None => format!("title {l:?}"),
            })
            .collect();
        format!(
            "SUBMIT queue kind {:?} held {} lists {named:?} (the first {first} run at once, the rest part by part)",
            Some(queue(this).kind),
            first < lists.len()
        )
    });
    let grouped = first > 1 && crate::host::late() && {
        let held = lock(&queue(this).held);
        held.is_empty()
            && host.send_in_groups(&lists[..first], crate::submission::queue::host_queues::host_queue_for(queue(this).kind))
    };
    if grouped {
    } else if first > 0 && crate::host::late() {
        let (taken, order) = crate::submission::list::detach(&lists[..first]);
        host.execute_late(taken, order, crate::submission::queue::host_queues::host_queue_for(queue(this).kind), [0; 2]);
    } else if first > 0 {
        let now: Vec<_> = lists[..first]
            .iter()
            .flat_map(|&l| crate::submission::list::host_lists_of(l))
            .collect();
        host.execute(&now);
        crate::submission::list::tables_done(&lists[..first]);
    }
    crate::presentation::framegen::dlssfg::submitted(lists);
    crate::presentation::framegen::hudless::submitted(lists);
    if first < lists.len() {
        let parts = crate::submission::list::detach_parts(&lists[first..]);
        static SEEN: AtomicU64 = AtomicU64::new(0);
        if SEEN.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::debug!(
                kind = queue(this).kind,
                lists = lists.len(),
                run_at_once = first,
                parts = parts.len(),
                waits = parts.iter().map(|p| p.0.len()).sum::<usize>(),
                "queues: a submission is given to its queue part by part (its lists wait for memory values)"
            );
        }
        {
            let mut held = lock(&queue(this).held);
            for (waits, taken, order) in parts {
                held.extend(waits.into_iter().map(Held::Value));
                held.push(Held::Run(taken, order, [0; 2]));
            }
        }
        let mut waiting = HOLDING_QUEUES.lock();
        if !waiting.contains(&(this as usize)) {
            waiting.push(this as usize);
        }
    }
    release_held(false, Releaser::Queue);
}

fn hold(this: This, what: impl FnOnce() -> Held) -> bool {
    if this.is_null() {
        return false;
    }
    let mut held = lock(&queue(this).held);
    if held.is_empty() {
        return false;
    }
    held.push(what());
    true
}

pub(crate) fn release_held(all: bool, by: Releaser) {
    if HOLDING_QUEUES.is_empty() {
        return;
    }
    let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Release);
    let _one = lock_release_pass(by);
    let mut at_value;
    loop {
        at_value = false;
        let queues = HOLDING_QUEUES.lock().clone();
        let mut moved = false;
        for q in queues {
            let queue = unsafe { &*(q as *const Queue) };
            let mut held = lock(&queue.held);
            loop {
                let met = match held.first() {
                    None => break,
                    Some(Held::Wait(fence, value))
                        if !all && crate::device::fence::value(fence.this()) < *value =>
                    {
                        queue.blocked_head.blocked();
                        break;
                    }
                    Some(Held::Value(wait)) => match value_met(wait) {
                        None if !all => {
                            queue.blocked_head.blocked();
                            at_value = true;
                            break;
                        }
                        met => met,
                    },
                    Some(_) => None,
                };
                match held.remove(0) {
                    Held::Wait(..) => queue.blocked_head.released(load_stall::Gate::Fence, all),
                    Held::Value(wait) => {
                        queue.blocked_head.released(load_stall::Gate::Value, all && met.is_none());
                        if let Some(after) = met
                            && let Some(Held::Run(_, _, behind)) = held.iter_mut().find(|h| matches!(h, Held::Run(..)))
                        {
                            for (b, a) in behind.iter_mut().zip(after) {
                                *b = (*b).max(a);
                            }
                        }
                        if all && met.is_none() {
                            static SEEN: AtomicU64 = AtomicU64::new(0);
                            if SEEN.fetch_add(1, Ordering::Relaxed) < 16 {
                                tracing::warn!(
                                    queue = format_args!("{q:#x}"),
                                    ?wait,
                                    "queues: a wait for a memory value was not met at a present; the queue runs on"
                                );
                            }
                        }
                    }
                    Held::Run(lists, order, after) => {
                        #[cfg(feature = "diagnostics")]
                        crate::diag::capture::op(q, || {
                            format!(
                                "RUN held submission of {} lists (forced {all})",
                                order.len()
                            )
                        });
                        #[cfg(feature = "diagnostics")]
                        {
                            let waits = held.iter().take_while(|h| matches!(h, Held::Value(_))).count();
                            if waits > 0
                                && matches!(held.get(waits), Some(Held::Run(..)))
                                && held[..waits].iter().all(|h| matches!(h, Held::Value(w) if w.met()))
                            {
                                crate::diag::copy_counts::add(crate::diag::copy_counts::C::PartsTogether, 1);
                            }
                        }
                        if crate::host::late()
                            && let Some(host) = crate::host::host()
                        {
                            let kind = queue.kind;
                            host.execute_late(lists, order, crate::submission::queue::host_queues::host_queue_for(kind), after);
                        } else {
                            let _ = after;
                            let ran = {
                                let runs: Vec<&crate::host::HostList> =
                                    order.iter().map(|&i| lists[i].host()).collect();
                                match crate::host::host() {
                                    Some(host) => {
                                        host.execute(&runs);
                                        true
                                    }
                                    None => false,
                                }
                            };
                            if ran {
                                crate::submission::list::recycle(lists, &order);
                            }
                        }
                        if all {
                            load_stall::flushed_run();
                            #[cfg(feature = "diagnostics")]
                            crate::diag::copy_counts::add(crate::diag::copy_counts::C::Forced, 1);
                            static ONCE: AtomicBool = AtomicBool::new(false);
                            if !ONCE.swap(true, Ordering::Relaxed) {
                                tracing::warn!(
                                    "queues: a queue still held a submission at a present; its fence was not reached"
                                );
                            }
                        }
                    }
                    Held::Signal(fence, value) => {
                        if !crate::host::late_signal(fence.this(), value) {
                            crate::device::fence::set(fence.this(), value);
                        }
                    }
                }
                moved = true;
            }
            if held.is_empty() {
                HOLDING_QUEUES.lock().retain(|&w| w != q);
            }
        }
        if !moved {
            break;
        }
    }
    set_value_stall(at_value);
}

pub(crate) fn held_report() -> Vec<String> {
    let Some(waiting) = HOLDING_QUEUES.try_lock() else {
        return vec!["queues: the list of waiting queues is locked".into()];
    };
    let mut lines = Vec::new();
    for &q in waiting.iter() {
        let queue = unsafe { &*(q as *const Queue) };
        let Ok(held) = queue.held.try_lock() else {
            lines.push(format!("queue {q:#x} kind {}: what it holds is locked", queue.kind));
            continue;
        };
        let stands = match held.first() {
            None => "nothing".to_string(),
            Some(Held::Wait(fence, value)) => {
                format!("a wait for the fence {:#x} to reach {value} (now {})", fence.at(), crate::device::fence::value(fence.this()))
            }
            Some(Held::Value(wait)) => format!("{wait:?} (in memory now: {:?})", wait.now()),
            Some(Held::Run(_, order, _)) => format!("a submission of {} lists", order.len()),
            Some(Held::Signal(fence, value)) => format!("a signal of the fence {:#x} to {value}", fence.at()),
        };
        let count = |f: fn(&Held) -> bool| held.iter().filter(|h| f(h)).count();
        let signals: Vec<String> = held
            .iter()
            .filter_map(|h| match h {
                Held::Signal(fence, value) => {
                    Some(format!("{:#x} to {value} (now {})", fence.at(), crate::device::fence::value(fence.this())))
                }
                _ => None,
            })
            .take(4)
            .collect();
        lines.push(format!(
            "queue {q:#x} kind {} stands at {stands}; behind it {} fence waits, {} value waits, {} submissions, {} signals {signals:?}",
            queue.kind,
            count(|h| matches!(h, Held::Wait(..))),
            count(|h| matches!(h, Held::Value(_))),
            count(|h| matches!(h, Held::Run(..))),
            count(|h| matches!(h, Held::Signal(..))),
        ));
    }
    lines
}

fn value_met(wait: &crate::submission::list::ValueWait) -> Option<[u64; 2]> {
    if wait.met() {
        return Some([0; 2]);
    }
    if crate::host::late() { crate::host::late_met(wait) } else { None }
}

fn queue<'a>(this: This) -> &'a Queue {
    unsafe { &*this.cast::<Queue>() }
}

pub(crate) extern "system" fn create(
    _: This,
    desc: *const QueueDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(&desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(?desc, "queues: command queue made");
    let queue = Box::new(Queue {
        object: if crate::device::title_device::newer() {
            Object::new(&NEWER_FUNCTIONS)
        } else {
            Object::new(&FUNCTIONS)
        },
        kind: desc.kind,
        desc,
        held: Default::default(),
        blocked_head: Default::default(),
    });
    object::hand_out(QUEUE, queue, iid, &QUEUE_INTERFACES, out)
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueueDescX {
    kind: u32,
    flags: u32,
    engine_or_pipe: u32,
    queue: u32,
}

pub(crate) extern "system" fn create_x(
    this: This,
    desc: *const QueueDescX,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    let Some(&x) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    tracing::debug!(desc = ?x, "queues: console command queue made");
    let desc = QueueDesc {
        kind: x.kind,
        priority: 0,
        flags: x.flags,
        nodes: 1,
    };
    create(this, &desc, iid, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        QUEUE,
        iid,
        object::is(iid, &QUEUE_INTERFACES).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed_held::<Queue, _>(this, || {
        let one = lock_release_pass(Releaser::Queue);
        let mut waiting = HOLDING_QUEUES.lock();
        waiting.retain(|&q| q != this as usize);
        (one, waiting)
    })
}

extern "system" fn execute(this: This, count: u32, lists: *const This) {
    if lists.is_null() {
        return;
    }
    let _timed = crate::diag::frame_waits::time_guest_call(crate::diag::frame_waits::GuestCall::Execute);
    let _spent = crate::host::execute_timed();
    crate::memory::census_paths::execute();
    let _ahead = crate::host::ahead::title_call();
    if let Some(host) = crate::host::host() {
        let lists = unsafe { std::slice::from_raw_parts(lists, count as usize) };
        kelvaroq_tracy::title_thread_name("title: submits");
        let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Queue);
        #[cfg(feature = "diagnostics")]
        crate::passes::submitted(
            this as usize,
            if this.is_null() { u32::MAX } else { queue(this).kind },
            lists.iter().flat_map(|&l| crate::submission::list::host_parts(l)),
        );
        if !this.is_null() {
            submit_in_parts(this, lists);
            return;
        }
        let kept = hold(this, || {
            let (taken, order) = crate::submission::list::detach(lists);
            Held::Run(taken, order, [0; 2])
        });
        #[cfg(feature = "diagnostics")]
        crate::diag::capture::op(this as usize, || {
            let kind = (!this.is_null()).then(|| queue(this).kind);
            let named: Vec<String> = lists
                .iter()
                .map(|&l| match crate::submission::list::host_list(l) {
                    Some(h) => format!("{:#x}", std::ptr::from_ref(h) as usize),
                    None => format!("title {l:?}"),
                })
                .collect();
            format!("SUBMIT queue kind {kind:?} held {kept} lists {named:?}")
        });
        if kept {
            return;
        }
        let host_lists: Vec<_> = lists
            .iter()
            .flat_map(|&l| crate::submission::list::host_lists_of(l))
            .collect();
        host.execute(&host_lists);
        crate::submission::list::tables_done(lists);
        release_held(false, Releaser::Queue);
        return;
    }
    let _ = this;
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Ordering::Relaxed) {
        tracing::warn!(count, "queues: command lists submitted with no host device to run them");
    }
}

#[repr(C)]
pub(crate) struct Plane {
    token: u64,
    count: u32,
    resources: *const This,
    _source: *const u8,
    _placement: *const u8,
    colour_space: u32,
    _rest: [u32; 7],
}
const _: () = assert!(std::mem::size_of::<Plane>() == 72);
const _: () = assert!(std::mem::offset_of!(Plane, colour_space) == 0x28);

#[derive(Debug, PartialEq, Eq)]
struct ShownPlanes {
    base: usize,
    over: Vec<usize>,
}

fn in_order(planes: usize) -> ShownPlanes {
    ShownPlanes { base: 0, over: (1..planes).collect() }
}

fn arranged(spaces: &[u32]) -> (ShownPlanes, usize, Option<usize>) {
    match crate::presentation::hdr::arrange(spaces) {
        Some(a) => (ShownPlanes { base: a.scene, over: a.interface.into_iter().collect() }, a.scene, a.interface),
        None => (in_order(spaces.len()), 0, (spaces.len() > 1).then_some(1)),
    }
}

fn shown_planes(planes: u32, parameters: *const Plane) -> ShownPlanes {
    if !crate::presentation::hdr::on() || planes == 0 || parameters.is_null() {
        return in_order(planes as usize);
    }
    let spaces: Vec<u32> = (0..planes as usize).map(|i| unsafe { (*parameters.add(i)).colour_space }).collect();
    let (shown, scene, interface) = arranged(&spaces);
    crate::presentation::hdr::set_frame(spaces[scene], interface.map(|i| spaces[i]));
    static SAID: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if *said != spaces {
        tracing::info!(
            spaces = ?spaces.iter().map(|s| format!("{s:#x}")).collect::<Vec<_>>(),
            base = shown.base,
            over = ?shown.over,
            "HDR: the colour spaces of the title's planes (said when they change); the scene shown under the interface"
        );
        *said = spaces;
    }
    shown
}
extern "system" fn execute_x(this: This, count: u32, lists: *const This, _token: u64, _flags: u32) {
    execute(this, count, lists);
}
extern "system" fn signal2_x(
    this: This,
    fence: This,
    value: u64,
    _bottom: *const u8,
    _top: *const u8,
) -> HRESULT {
    signal(this, fence, value)
}
extern "system" fn marker(_: This) {}
extern "system" fn signal(this: This, fence: This, value: u64) -> HRESULT {
    if fence.is_null() {
        return E_INVALIDARG;
    }
    let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Signal);
    let _timed = crate::diag::frame_waits::time_guest_call(crate::diag::frame_waits::GuestCall::Signal);
    crate::diag::frame_waits::record_guest_signal(fence as usize, value);
    if hold(this, || Held::Signal(crate::device::fence::Kept::new(fence), value)) {
        return S_OK;
    }
    if crate::host::late_signal(fence, value) {
        return S_OK;
    }
    let _ = this;
    crate::device::fence::signal(fence, value)
}
extern "system" fn wait(this: This, fence: This, value: u64) -> HRESULT {
    if fence.is_null() {
        return E_INVALIDARG;
    }
    let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Wait);
    let _timed = crate::diag::frame_waits::time_guest_call(crate::diag::frame_waits::GuestCall::Wait);
    if !this.is_null() {
        let now = crate::device::fence::value(fence);
        {
            static WAIT_CALLS_LOGGED: AtomicU64 = AtomicU64::new(0);
            if WAIT_CALLS_LOGGED.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::debug!(kind = queue(this).kind, now, value, "queues: a queue is told to wait for a fence");
            }
        }
        #[cfg(feature = "diagnostics")]
        crate::diag::capture::op(this as usize, || format!("WAIT queue kind {} for fence {fence:?} value {value} (now {now})", queue(this).kind));
        let behind = {
            let mut held = lock(&queue(this).held);
            let behind = !held.is_empty() || now < value;
            if behind {
                held.push(Held::Wait(crate::device::fence::Kept::new(fence), value));
            }
            behind
        };
        if behind {
            static SEEN: AtomicU64 = AtomicU64::new(0);
            if SEEN.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::debug!(
                    kind = queue(this).kind,
                    now,
                    value,
                    "queues: a queue waits for a fence not reached yet"
                );
            }
        }
        if behind {
            {
                let mut waiting = HOLDING_QUEUES.lock();
                if !waiting.contains(&(this as usize)) {
                    waiting.push(this as usize);
                }
            }
            release_held(false, Releaser::Queue);
        }
    }
    let _ = (this, value);
    S_OK
}
extern "system" fn timestamp_frequency(_: This, out: *mut u64) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    unsafe { out.write(GPU_TICKS_PER_SECOND) };
    S_OK
}
const GPU_TICKS_PER_SECOND: u64 = 100_000_000;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Written {
    Value(u64),
    GpuTimestamp,
    SystemTimestamp,
    Mapped(usize),
    Answer(usize),
    Own(u64),
    Add(usize),
}

impl Written {
    pub(crate) fn write(self, at: *mut u8, bytes: usize) {
        let own = || {
            unsafe { &*at.cast::<std::sync::atomic::AtomicU64>() }
        };
        match self {
            Written::Own(v) => {
                own().store(v, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            Written::Add(from) => {
                let n = unsafe { std::ptr::read_volatile(from as *const u64) };
                own().fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            _ => {}
        }
        let value = match self {
            Written::Value(v) => v,
            Written::GpuTimestamp => {
                static CLOCK_START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                let elapsed = CLOCK_START.get_or_init(std::time::Instant::now).elapsed();
                (elapsed.as_nanos() / (1_000_000_000 / u128::from(GPU_TICKS_PER_SECOND))) as u64
            }
            Written::SystemTimestamp => read_performance_counter(),
            Written::Mapped(from) => unsafe { std::ptr::read_volatile(from as *const u64) },
            Written::Answer(from) => crate::submission::query::landed(from),
            Written::Own(_) | Written::Add(_) => return,
        };
        unsafe {
            if bytes == 4 {
                at.cast::<u32>().write_unaligned(value as u32);
            } else {
                at.cast::<u64>().write_unaligned(value);
            }
        }
        #[cfg(feature = "diagnostics")]
        crate::memory::streamed::card_pieces::ours(at as usize, bytes, crate::memory::streamed::card_pieces::Ours::BottomOfPipe);
        crate::memory::fed_heap::layer_wrote(at as usize, bytes);
    }
}

fn read_performance_counter() -> u64 {
    let mut count = 0;
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut count) };
    count as u64
}

static PRESENT_COUNT: AtomicU64 = AtomicU64::new(0);

fn title_rate_cap() {
    static CAP: std::sync::OnceLock<Option<std::time::Duration>> = std::sync::OnceLock::new();
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let Some(interval) = *CAP.get_or_init(|| {
        let n = std::env::var("KELVAROQ_TITLE_FPS_CAP").ok()?.trim().parse::<u32>().ok().filter(|n| (1..=240).contains(n))?;
        tracing::warn!(n, "title rate cap: the title's presents at {n} a second at most (KELVAROQ_TITLE_FPS_CAP, a card test's switch)");
        Some(std::time::Duration::from_secs_f64(1.0 / f64::from(n)))
    }) else {
        return;
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(at) = *last {
        let next = at + interval;
        let now = std::time::Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        }
    }
    *last = Some(std::time::Instant::now());
}

static PRESENT_HOOK: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

pub fn on_present(hook: fn()) {
    let _ = PRESENT_HOOK.set(hook);
}

pub(crate) fn presented() -> u64 {
    PRESENT_COUNT.load(Ordering::Relaxed)
}

extern "system" fn present(
    this: This,
    planes: u32,
    plane_parameters: *const Plane,
    _parameters: *const u8,
) -> HRESULT {
    kelvaroq_tracy::title_thread_name("title: presents");
    crate::host::ahead::observe(crate::host::ahead::Observe::Present);
    if crate::host::compute_queue::asynchronous() && !present_wait::ready(this) {
        tracing::error!("queues: present timed out behind a guest wait");
        return windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING.0;
    }
    crate::host::presenting();
    crate::pipeline::screen_effects::presented();
    let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Present);
    let _timed = crate::diag::frame_waits::time_guest_call(crate::diag::frame_waits::GuestCall::Present);
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::mark_present_call();
    #[cfg(feature = "diagnostics")]
    crate::diag::pass_recorder::mark_present_start();
    let releasing = load_stall::stamp();
    if !crate::host::compute_queue::asynchronous() {
        if crate::host::late() {
            release_held(false, Releaser::Present);
        }
        release_held(true, Releaser::Present);
    }
    load_stall::releasing_at_present(releasing);
    let frame = PRESENT_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if frame.is_power_of_two() {
        let (draws, dispatches) = crate::submission::list::take_counts();
        let (drawn, dispatched) = {
            static DRAWN: AtomicU64 = AtomicU64::new(0);
            static DISPATCHED: AtomicU64 = AtomicU64::new(0);
            let since = |last: &AtomicU64, now: u64| now - last.swap(now, Ordering::Relaxed);
            (
                since(&DRAWN, crate::submission::draw::drawn()),
                since(&DISPATCHED, crate::submission::draw::dispatched()),
            )
        };
        tracing::debug!(
            frame,
            draws,
            drawn,
            dispatches,
            dispatched,
            "present: draws and dispatches since the last line, and those run on the host"
        );
        if frame >= 256 {
            let (hits, misses) = crate::pipeline::shader_cache::counts();
            tracing::debug!(hits, misses, "shaders: from the cache and translated so far");
        }
    }
    crate::diag::capture::track_present_draws(frame, crate::submission::draw::drawn());
    crate::diag::pass_watch::presented();
    #[cfg(feature = "diagnostics")]
    crate::diag::capture::diffuse::finish(frame);
    crate::pipeline::prepare::presented(crate::submission::list::draws_recorded());
    crate::textures::anisotropy::presented();
    #[cfg(feature = "diagnostics")]
    if crate::diag::capture::is_full_capture_frame(frame) {
        crate::diag::capture::dump_render_targets(frame);
    }
    let shown_planes = shown_planes(planes, plane_parameters);
    if planes > 0
        && !plane_parameters.is_null()
        && let Some(plane) = unsafe { plane_parameters.add(shown_planes.base).as_ref() }
        && plane.count > 0
        && !plane.resources.is_null()
        && let resource = unsafe { *plane.resources }
        && let Some((texture, _)) = crate::textures::resource::host_side(resource)
        && let Some(host) = crate::host::host()
    {
        #[cfg(feature = "diagnostics")]
        if crate::diag::capture::is_full_capture_frame(frame) {
            tracing::debug!(frame, resource = ?resource, layouts = ?texture.layouts(), "present: a captured frame's picture");
        }
        let over: Vec<_> = shown_planes
            .over
            .iter()
            .filter_map(|&i| unsafe {
                let plane = &*plane_parameters.add(i);
                (plane.count > 0 && !plane.resources.is_null())
                    .then(|| crate::textures::resource::host_copy(*plane.resources))
                    .flatten()
            })
            .collect();
        crate::submission::sensitive::presented(std::iter::once(&texture.texture).chain(over.iter().map(|plane| &plane.texture)));
        crate::memory::copy_back::origin::presented(&texture, frame);
        if crate::presentation::framegen::hudless::looking() {
            crate::presentation::framegen::hudless::presents(resource);
        }
        title_rate_cap();
        let reflex = crate::presentation::reflex::present_begin();
        let shown = host.present(&texture, &over, frame);
        if shown.is_some() {
            crate::presentation::lead::presented(crate::host::started());
        }
        crate::presentation::reflex::present_end(reflex);
        if shown.is_some() {
            crate::textures::mips::timing::presented(frame);
        }
        #[cfg(feature = "diagnostics")]
        log_black_frame(frame, resource, shown);
        #[cfg(not(feature = "diagnostics"))]
        let _ = shown;
    }
    #[cfg(feature = "diagnostics")]
    crate::diag::pass_recorder::close_presented_frame(frame);
    if let Some(hook) = PRESENT_HOOK.get() {
        hook();
    }
    kelvaroq_tracy::frame_mark();
    S_OK
}
#[cfg(feature = "diagnostics")]
fn log_black_frame(frame: u64, resource: This, shown: Option<bool>) {
    static LAST_PRESENT: std::sync::Mutex<(bool, u64, u64)> = std::sync::Mutex::new((false, 0, 0));
    let mut last = LAST_PRESENT.lock().unwrap_or_else(|e| e.into_inner());
    let drawn = crate::submission::draw::drawn();
    let black = shown.unwrap_or(false);
    let draws = crate::submission::draw::take_frame();
    if black && !last.0 {
        last.2 += 1;
        tracing::debug!(
            frame,
            resource = ?resource,
            draws = drawn - last.1,
            copied = shown.is_some(),
            black_frames = last.2,
            levels = ?crate::diag::capture::recent_probe_levels(),
            "present: a black frame after a frame that was not"
        );
        for d in draws {
            tracing::trace!("present: black frame {frame}, draw: {d}");
        }
        RECHECK_FRAME.store(frame + 6, Ordering::Relaxed);
    }
    static RECHECK_FRAME: AtomicU64 = AtomicU64::new(0);
    if RECHECK_FRAME.load(Ordering::Relaxed) == frame {
        tracing::debug!(frame, levels = ?crate::diag::capture::recent_probe_levels(), "present: levels six frames after the black frame");
    }
    *last = (black, drawn, last.2);
}

extern "system" fn desc(this: This, out: *mut QueueDesc) {
    if !out.is_null() {
        unsafe { out.write(queue(this).desc) };
    }
}

const OLDER_LAYOUT_SLOTS: [(usize, *const ()); 14] = [
    (0, query as *const ()),
    (2, release as *const ()),
    (7, object::parent_device as *const ()),
    (10, execute as *const ()),
    (11, marker as *const ()),
    (12, marker as *const ()),
    (13, marker as *const ()),
    (14, signal as *const ()),
    (15, wait as *const ()),
    (16, timestamp_frequency as *const ()),
    (26, desc as *const ()),
    (30, present as *const ()),
    (33, execute_x as *const ()),
    (32, signal2_x as *const ()),
];

const fn slot_in_newer_layout(slot: usize) -> usize {
    if slot >= 14 { slot + 2 } else { slot }
}

const fn queue_table(newer: bool) -> [*const (); 38] {
    let mut f = object::d3d12_object(object::missing_table::<QUEUE, 38>());
    let mut i = 0;
    while i < OLDER_LAYOUT_SLOTS.len() {
        let (slot, method) = OLDER_LAYOUT_SLOTS[i];
        f[if newer { slot_in_newer_layout(slot) } else { slot }] = method;
        i += 1;
    }
    f
}

static FUNCTIONS: Table<38> = Table(queue_table(false));
static NEWER_FUNCTIONS: Table<38> = Table(queue_table(true));
