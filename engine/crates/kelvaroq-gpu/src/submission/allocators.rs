// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use windows::Win32::Graphics::Direct3D12::*;

mod due;

pub(crate) use due::{MOST as DUE_MOST, reset_due};

pub(crate) const DIRECT: usize = 0;
pub(crate) const COPY: usize = 1;
const LIST_TYPES: [D3D12_COMMAND_LIST_TYPE; 2] = [D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_LIST_TYPE_COPY];

struct PooledAllocator {
    allocator: ID3D12CommandAllocator,
    kind: usize,
    state: Mutex<State>,
}

unsafe impl Send for PooledAllocator {}
unsafe impl Sync for PooledAllocator {}

#[derive(Default)]
struct State {
    lists: u32,
    leases: u32,
    recording: Option<u64>,
    taken: bool,
    frame: u64,
    thread: u64,
    home: Option<Weak<Home>>,
    due: bool,
}

impl Drop for PooledAllocator {
    fn drop(&mut self) {
        BY_KIND[self.kind][LIVE].fetch_sub(1, Relaxed);
    }
}

pub(crate) struct Lease {
    pooled: Arc<PooledAllocator>,
    id: u64,
    recording: AtomicBool,
}

static NEXT_LEASE: AtomicU64 = AtomicU64::new(1);

fn end_recording(state: &mut State, id: u64) {
    if state.recording == Some(id) {
        state.recording = None;
    }
}

impl Lease {
    fn new(pooled: Arc<PooledAllocator>, id: u64) -> Self {
        Self { pooled, id, recording: AtomicBool::new(true) }
    }

    pub(crate) fn closed(&self) {
        if self.recording.swap(false, Relaxed) {
            end_recording(&mut lock_state(&self.pooled), self.id);
        }
    }

    pub(crate) fn closer(&self) -> impl FnOnce() + Send + 'static {
        let (pooled, id) = (Arc::clone(&self.pooled), self.id);
        move || end_recording(&mut lock_state(&pooled), id)
    }

    #[cfg(test)]
    pub(crate) fn recording_probe(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let pooled = Arc::downgrade(&self.pooled);
        let id = self.id;
        Arc::new(move || pooled.upgrade().is_some_and(|p| lock_state(&p).recording == Some(id)))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = lock_state(&self.pooled);
        if *self.recording.get_mut() {
            end_recording(&mut state, self.id);
        }
        state.leases -= 1;
        if state.leases == 0 && !state.taken {
            drop(state);
            recycle(self.pooled.clone());
        }
    }
}

fn lock_state(pooled: &PooledAllocator) -> std::sync::MutexGuard<'_, State> {
    pooled.state.lock().unwrap_or_else(|e| e.into_inner())
}

static IDLE: Mutex<[Vec<Arc<PooledAllocator>>; 2]> = Mutex::new([Vec::new(), Vec::new()]);

fn by_thread() -> bool {
    *BY_THREAD.get_or_init(|| {
        let on = by_thread_for(std::env::var("KELVAROQ_ALLOCATORS_BY_THREAD").ok().as_deref());
        tracing::info!(
            on,
            keep = stock_limit(DIRECT),
            "command allocators: each thread takes again the ones it bound, kept in a stock of its own \
             (KELVAROQ_ALLOCATORS_BY_THREAD)"
        );
        on
    })
}

fn by_thread_for(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}
static BY_THREAD: OnceLock<bool> = OnceLock::new();

const KEEP: usize = 8;

fn stock_limit(kind: usize) -> usize {
    if kind == DIRECT && super::recycling::enabled() { KEEP + 2 } else { KEEP }
}

#[derive(Default)]
struct Home {
    stock: Mutex<[Vec<Arc<PooledAllocator>>; 2]>,
}

impl Drop for Home {
    fn drop(&mut self) {
        let stock = self.stock.get_mut().unwrap_or_else(|e| e.into_inner());
        if crate::host::arc::commands::keep() {
            let mut idle = IDLE.lock().unwrap_or_else(|e| e.into_inner());
            for (kind, kept) in stock.iter_mut().enumerate() {
                idle[kind].append(kept);
            }
            return;
        }
        for (counters, kept) in BY_KIND.iter().zip(stock.iter()) {
            counters[GONE].fetch_add(kept.len() as u64, Relaxed);
        }
    }
}

static HOMES: Mutex<Vec<Weak<Home>>> = Mutex::new(Vec::new());

static NEXT_THREAD: AtomicU64 = AtomicU64::new(1);

fn recycle(pooled: Arc<PooledAllocator>) {
    let kind = pooled.kind;
    let (home, recording) = {
        let state = lock_state(&pooled);
        (state.home.clone(), state.recording)
    };
    if let Some(id) = recording {
        crate::host::fail(format_args!("a command allocator is reset while lease {id} records into it"));
    }
    let home = match home.as_ref().map(Weak::upgrade) {
        None => None,
        Some(Some(home)) => Some(home),
        Some(None) if crate::host::arc::commands::keep() => None,
        Some(None) => {
            BY_KIND[kind][GONE].fetch_add(1, Relaxed);
            return;
        }
    };
    let pooled = if crate::submission::retire::hands_over() {
        match due::hand_over(pooled) {
            Ok(()) => return,
            Err(full) => {
                crate::submission::retire::fell_back();
                full
            }
        }
    } else {
        pooled
    };
    crate::submission::retire::timed(|| {
        reset(&pooled);
        park(pooled, home);
    });
}

fn reset(pooled: &PooledAllocator) {
    {
        let state = lock_state(pooled);
        if let Some(id) = state.recording {
            crate::host::fail(format_args!("a command allocator is reset while lease {id} records into it"));
        }
        if state.due {
            crate::host::fail(format_args!("a command allocator is reset while it waits for its reset elsewhere"));
        }
    }
    if let Err(e) = unsafe { pooled.allocator.Reset() } {
        crate::host::fail(format_args!("a command allocator did not reset ({e})"));
    }
    let kind = pooled.kind;
    POOL_COUNTERS[RESETS].fetch_add(1, Relaxed);
    let lists = u64::from(std::mem::take(&mut lock_state(pooled).lists));
    BY_KIND[kind][RESET_EVER].fetch_add(1, Relaxed);
    BY_KIND[kind][WINDOW_RESETS].fetch_add(1, Relaxed);
    BY_KIND[kind][WINDOW_LISTS].fetch_add(lists, Relaxed);
    BY_KIND[kind][MOST_LISTS].fetch_max(lists, Relaxed);
}

fn park(pooled: Arc<PooledAllocator>, home: Option<Arc<Home>>) {
    let kind = pooled.kind;
    match home {
        None => IDLE.lock().unwrap_or_else(|e| e.into_inner())[kind].push(pooled),
        Some(home) => {
            let mut stock = home.stock.lock().unwrap_or_else(|e| e.into_inner());
            if crate::host::arc::commands::keep() || stock[kind].len() < stock_limit(kind) {
                stock[kind].push(pooled);
            } else {
                drop(stock);
                BY_KIND[kind][OVER].fetch_add(1, Relaxed);
            }
        }
    }
}

struct Bound {
    frame: u64,
    by_kind: [Vec<Arc<PooledAllocator>>; 2],
    thread: u64,
    home: Option<Arc<Home>>,
}

impl Bound {
    fn unbind_all(&mut self) {
        for pooled in self.by_kind.iter_mut().flat_map(|bound| bound.drain(..)) {
            BY_KIND[pooled.kind][TIED].fetch_sub(1, Relaxed);
            let mut state = lock_state(&pooled);
            state.taken = false;
            if state.leases == 0 {
                drop(state);
                recycle(pooled);
            }
        }
        for bound in &mut self.by_kind {
            if !super::recycling::enabled() || bound.capacity() > 32 {
                *bound = Vec::new();
            }
        }
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.unbind_all();
    }
}

thread_local! {
    static BOUND: RefCell<Bound> = const {
        RefCell::new(Bound { frame: 0, by_kind: [Vec::new(), Vec::new()], thread: 0, home: None })
    };
}

fn lease_with<T>(
    kind: usize,
    with: impl FnOnce(&ID3D12CommandAllocator) -> windows::core::Result<T>,
) -> windows::core::Result<(Lease, T)> {
    lease_with_at(kind, crate::submission::queue::presented(), with)
}

fn lease_with_at<T>(
    kind: usize,
    frame: u64,
    with: impl FnOnce(&ID3D12CommandAllocator) -> windows::core::Result<T>,
) -> windows::core::Result<(Lease, T)> {
    let id = NEXT_LEASE.fetch_add(1, Relaxed);
    let pooled = BOUND
        .try_with(|taken| -> windows::core::Result<Arc<PooledAllocator>> {
            let mut taken = taken.borrow_mut();
            if taken.frame != frame {
                taken.unbind_all();
                taken.frame = frame;
            }
            let fresh = crate::host::arc::commands::per_list();
            let found = taken.by_kind[kind]
                .iter()
                .find(|p| (!fresh || unused_since_reset(p)) && begin_recording(p, frame, id))
                .cloned();
            match found {
                Some(p) => Ok(p),
                None => {
                    if taken.thread == 0 {
                        taken.thread = NEXT_THREAD.fetch_add(1, Relaxed);
                    }
                    if by_thread() && taken.home.is_none() {
                        let home = Arc::new(Home::default());
                        HOMES.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::downgrade(&home));
                        taken.home = Some(home);
                    }
                    let p = take(kind, Taker::Thread(taken.thread, taken.home.as_ref()))?;
                    begin_recording(&p, frame, id);
                    taken.by_kind[kind].push(p.clone());
                    BY_KIND[kind][TIED].fetch_add(1, Relaxed);
                    Ok(p)
                }
            }
        })
        .unwrap_or_else(|_| {
            let p = take(kind, Taker::OneList)?;
            begin_recording(&p, frame, id);
            Ok(p)
        })?;
    let lease = Lease::new(pooled, id);
    POOL_COUNTERS[OPENED].fetch_add(1, Relaxed);
    let made = with(&lease.pooled.allocator)?;
    Ok((lease, made))
}

fn unused_since_reset(pooled: &PooledAllocator) -> bool {
    lock_state(pooled).lists == 0
}

fn begin_recording(pooled: &PooledAllocator, frame: u64, id: u64) -> bool {
    let mut state = lock_state(pooled);
    if state.recording.is_some() {
        return false;
    }
    state.recording = Some(id);
    state.leases += 1;
    state.lists += 1;
    if state.frame != frame {
        state.frame = frame;
        POOL_COUNTERS[IN_USE].fetch_add(1, Relaxed);
    }
    true
}

#[derive(Clone, Copy)]
enum Taker<'a> {
    Thread(u64, Option<&'a Arc<Home>>),
    OneList,
}

fn take(kind: usize, taker: Taker<'_>) -> windows::core::Result<Arc<PooledAllocator>> {
    let own = match taker {
        Taker::Thread(_, Some(home)) => home.stock.lock().unwrap_or_else(|e| e.into_inner())[kind].pop(),
        _ => None,
    };
    let kept = own.or_else(|| IDLE.lock().unwrap_or_else(|e| e.into_inner())[kind].pop());
    let kept = kept.or_else(|| {
        let home = match taker {
            Taker::Thread(_, home) => home,
            Taker::OneList => None,
        };
        let back = due::take_back(kind, home)?;
        crate::submission::retire::timed(|| reset(&back));
        Some(back)
    });
    let from_stock = kept.is_some();
    let pooled = match kept {
        Some(p) => p,
        None => {
            let Some(device) = device() else {
                return Err(windows::core::Error::empty());
            };
            crate::diag::objects_made::at(if kind == COPY { "copy command allocator" } else { "command allocator" }, 0);
            let allocator: ID3D12CommandAllocator = unsafe { device.CreateCommandAllocator(LIST_TYPES[kind]) }?;
            BY_KIND[kind][LIVE].fetch_add(1, Relaxed);
            BY_KIND[kind][MADE_EVER].fetch_add(1, Relaxed);
            Arc::new(PooledAllocator { allocator, kind, state: Mutex::default() })
        }
    };
    let mut state = lock_state(&pooled);
    match taker {
        Taker::Thread(thread, home) => {
            state.taken = true;
            if from_stock {
                let by = if state.thread == thread { SAME_THREAD } else { OTHER_THREAD };
                BY_KIND[kind][by].fetch_add(1, Relaxed);
            }
            state.thread = thread;
            if let Some(home) = home {
                state.home = Some(Arc::downgrade(home));
            }
        }
        Taker::OneList => state.taken = false,
    }
    drop(state);
    Ok(pooled)
}

fn device() -> Option<ID3D12Device> {
    #[cfg(test)]
    if let Some(device) = tests::device() {
        return Some(device);
    }
    crate::host::host().map(|h| h.device.clone())
}

pub(crate) fn open(kind: usize, list: &ID3D12GraphicsCommandList) -> windows::core::Result<Lease> {
    lease_with(kind, |allocator| unsafe { list.Reset(allocator, None) }).map(|(lease, ())| lease)
}

pub(crate) fn create(kind: usize, device: &ID3D12Device) -> windows::core::Result<(Lease, ID3D12GraphicsCommandList)> {
    lease_with(kind, |allocator| unsafe { device.CreateCommandList(0, LIST_TYPES[kind], allocator, None) })
}

pub(crate) fn closed_list(kind: usize, device: &ID3D12Device) -> windows::core::Result<ID3D12GraphicsCommandList> {
    use windows::core::Interface;
    unsafe { device.cast::<ID3D12Device4>()?.CreateCommandList1(0, LIST_TYPES[kind], D3D12_COMMAND_LIST_FLAG_NONE) }
}

const IN_USE: usize = 0;
const RESETS: usize = 1;
const OPENED: usize = 2;
const LEFT_OUT: usize = 3;
static POOL_COUNTERS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

const LIVE: usize = 0;
const TIED: usize = 1;
const MADE_EVER: usize = 2;
const RESET_EVER: usize = 3;
const WINDOW_RESETS: usize = 4;
const WINDOW_LISTS: usize = 5;
const MOST_LISTS: usize = 6;
const GONE: usize = 7;
const OVER: usize = 8;
const SAME_THREAD: usize = 9;
const OTHER_THREAD: usize = 10;
static BY_KIND: [[AtomicU64; 11]; 2] = [const { [const { AtomicU64::new(0) }; 11] }; 2];

static SAID_MS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn skipped() {
    POOL_COUNTERS[LEFT_OUT].fetch_add(1, Relaxed);
}

#[cfg(feature = "diagnostics")]
static SENT_WITHOUT_WORK: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
pub(crate) fn sent_untouched() {
    SENT_WITHOUT_WORK.fetch_add(1, Relaxed);
}

fn homes() -> ([usize; 2], [usize; 2], usize) {
    let mut homes = HOMES.lock().unwrap_or_else(|e| e.into_inner());
    homes.retain(|h| h.strong_count() > 0);
    let (mut free, mut most) = ([0; 2], [0; 2]);
    for home in homes.iter().filter_map(Weak::upgrade) {
        let stock = home.stock.lock().unwrap_or_else(|e| e.into_inner());
        for k in [DIRECT, COPY] {
            free[k] += stock[k].len();
            most[k] = most[k].max(stock[k].len());
        }
    }
    (free, most, homes.len())
}

pub(crate) fn log(frames: f64) {
    let [used, reset, lists, skipped] = [IN_USE, RESETS, OPENED, LEFT_OUT].map(|i| POOL_COUNTERS[i].swap(0, Relaxed));
    let idle = IDLE.lock().unwrap_or_else(|e| e.into_inner()).each_ref().map(Vec::len);
    let stocks = homes();
    let free_by_kind = [DIRECT, COPY].map(|k| idle[k] + stocks.0[k]);
    let free = free_by_kind.iter().sum::<usize>();
    let live = BY_KIND.each_ref().map(|k| k[LIVE].load(Relaxed));
    say_by_kind(live, free_by_kind, stocks);
    crate::submission::retire::log();
    #[cfg(feature = "diagnostics")]
    let untouched = format!(
        "; host lists sent that hold no work (no draw, dispatch, copy, clear, texture state or bottom-of-pipe write) {:.1}",
        SENT_WITHOUT_WORK.swap(0, Relaxed) as f64 / frames
    );
    #[cfg(not(feature = "diagnostics"))]
    let untouched = "";
    tracing::debug!(
        "command allocators a frame: {:.1} recorded into, {:.1} lists opened on them ({:.1} an allocator), {:.1} reset; \
         {} alive, {free} of them reset and free; host lists not sent as they held nothing {:.1}{untouched}",
        used as f64 / frames,
        lists as f64 / frames,
        lists as f64 / used.max(1) as f64,
        reset as f64 / frames,
        live.iter().sum::<u64>(),
        skipped as f64 / frames,
    );
}

fn say_by_kind(live: [u64; 2], free_by_kind: [usize; 2], (in_homes, most, threads): ([usize; 2], [usize; 2], usize)) {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    let said = SAID_MS.load(Relaxed);
    if (said != 0 && now.saturating_sub(said) < 10_000)
        || SAID_MS.compare_exchange(said, now.max(1), Relaxed, Relaxed).is_err()
    {
        return;
    }
    let kind = |k: usize, name: &str| {
        let c = BY_KIND[k].each_ref().map(|c| c.load(Relaxed));
        let [resets, lists] = [WINDOW_RESETS, WINDOW_LISTS].map(|i| BY_KIND[k][i].swap(0, Relaxed));
        let free = free_by_kind[k] as u64;
        let own = if by_thread() {
            format!(
                "; in {threads} threads' own stocks {} (at most {} in one), let go as their thread was gone {}, \
                 past the {} a thread keeps {}",
                in_homes[k], most[k], c[GONE], stock_limit(k), c[OVER]
            )
        } else {
            String::new()
        };
        format!(
            "{name} {} alive, {free} free, {} bound, {} held; {} made and {} reset since the start; lists between two \
             resets {} at most, {:.1} on average; taken again from a free stock by the thread that last bound them \
             {}, by another thread {}{own}",
            live[k],
            c[TIED],
            live[k].saturating_sub(free).saturating_sub(c[TIED]),
            c[MADE_EVER],
            c[RESET_EVER],
            c[MOST_LISTS],
            lists as f64 / resets.max(1) as f64,
            c[SAME_THREAD],
            c[OTHER_THREAD],
        )
    };
    tracing::info!("command allocators: {}; {}", kind(DIRECT, "direct"), kind(COPY, "copy"));
}
