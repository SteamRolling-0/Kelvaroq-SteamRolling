use crate::memory::commit::{self, MB_PER_WORKER};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

mod paging;

const RESERVE_MB: u64 = 4096;
const IMMEDIATE_MB: u64 = 1536;
const POLL: Duration = Duration::from_millis(100);
const MAX_PAUSE: Duration = Duration::from_secs(5);

fn enabled(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        enabled(
            std::env::var("KELVAROQ_COMPILE_COMMIT_GUARD")
                .ok()
                .as_deref(),
        )
    })
}

const EIGHT_UP_TO_MB: u64 = 32 * 1024 + 512;

static HELD_UP_TO_MB: AtomicU64 = AtomicU64::new(EIGHT_UP_TO_MB);

pub(super) fn for_preparation() {
    HELD_UP_TO_MB.store(0, Ordering::Relaxed);
}

fn maximum(total_mb: u64) -> usize {
    maximum_up_to(total_mb, HELD_UP_TO_MB.load(Ordering::Relaxed))
}

fn maximum_up_to(total_mb: u64, held_up_to_mb: u64) -> usize {
    if total_mb <= held_up_to_mb { 8 } else { 32 }
}

pub(super) fn workers(count: usize) -> usize {
    if on() {
        count.min(maximum(commit::room().total_mb))
    } else {
        count
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    total: u64,
    ram: u64,
    address: u64,
    margin: u64,
    growth: u64,
}

impl Sample {
    fn read() -> Self {
        let (room, address, ceiling) = commit::compile_room();
        Self::from_room(room, address, ceiling, paging::growth_mb)
    }

    fn from_room(
        room: commit::Room,
        address: u64,
        ceiling: u64,
        growth: impl FnOnce() -> u64,
    ) -> Self {
        let margin = room.margin_mb.min(ceiling);
        let growth = if (IMMEDIATE_MB..RESERVE_MB).contains(&margin) && ceiling >= RESERVE_MB {
            growth().min(ceiling.saturating_sub(margin))
        } else {
            0
        };
        Self {
            total: room.total_mb,
            ram: room.available_mb,
            address,
            margin,
            growth,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Deferred,
    Serial,
    Limited,
    Normal,
}

#[derive(Default)]
struct State {
    held: bool,
    paused: Option<Instant>,
    last: Option<(Instant, Mode, usize)>,
}

impl State {
    fn step(&mut self, s: Sample, now: Instant) -> (Mode, usize) {
        let free = s.address.min(s.ram).min(s.margin);
        self.held = if self.held { free <= 3072 } else { free < 2048 };
        let (mode, slots) = if s.total == 0
            || s.margin < IMMEDIATE_MB
            || s.margin.saturating_add(s.growth) < RESERVE_MB
        {
            (Mode::Deferred, 0)
        } else if s.ram < 1024 || s.address < 1024 || s.margin < RESERVE_MB {
            (Mode::Serial, 1)
        } else {
            let spare = s.margin.saturating_sub(RESERVE_MB);
            let slots = (spare.min(s.ram).min(s.address) / MB_PER_WORKER).max(1) as usize;
            let cap = maximum(s.total);
            if self.held || slots < cap {
                (Mode::Limited, slots.min(if self.held { 2 } else { cap }))
            } else {
                (Mode::Normal, cap)
            }
        };
        if slots == 0 {
            self.paused.get_or_insert(now);
        } else {
            self.paused = None;
        }
        self.last = Some((now, mode, slots));
        (mode, slots)
    }

    fn expired(&self, now: Instant) -> bool {
        self.paused
            .is_some_and(|at| now.saturating_duration_since(at) >= MAX_PAUSE)
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    held: false,
    paused: None,
    last: None,
});

fn measure(fresh: bool) -> usize {
    let now = Instant::now();
    if !fresh && let Some(n) = recent(now) {
        return n;
    }
    let sample = Sample::read();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, _, slots)) = state.last
        && at > now
    {
        return slots;
    }
    let before = state.last.map(|(_, mode, _)| mode);
    let (mode, slots) = state.step(sample, now);
    drop(state);
    if before != Some(mode) {
        tracing::info!(target: kelvaroq_core::logging::PRECOMPILE, ?mode, slots, ?sample,
            "pipeline compilation memory");
    }
    slots
}

fn recent(now: Instant) -> Option<usize> {
    let (at, _, slots) = STATE.lock().unwrap_or_else(|e| e.into_inner()).last?;
    (now.saturating_duration_since(at) < POLL).then_some(slots)
}

pub(super) fn limit() -> usize {
    if on() { measure(false) } else { usize::MAX }
}

#[cfg(test)]
thread_local! {
    static DRIVER_SAMPLE: Cell<Option<Sample>> = const { Cell::new(None) };
}

pub(super) fn driver_limit() -> Option<usize> {
    #[cfg(test)]
    if let Some(sample) = DRIVER_SAMPLE.get() {
        return Some(State::default().step(sample, Instant::now()).1);
    }
    on().then(|| measure(true))
}

pub(super) fn expired() -> bool {
    on() && STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .expired(Instant::now())
}

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

pub(super) struct Permit<'a>(Option<&'a AtomicUsize>);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if let Some(active) = self.0 {
            active.fetch_sub(1, Ordering::Release);
        }
    }
}

#[derive(Debug)]
pub(super) enum Blocked {
    Refresh,
    Full,
}

fn reserve<T>(
    active: &AtomicUsize,
    allowed: usize,
    pop: impl FnOnce() -> Option<T>,
) -> Result<Option<(T, Permit<'_>)>, Blocked> {
    active
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |busy| {
            (busy < allowed).then_some(busy + 1)
        })
        .map_err(|_| Blocked::Full)?;
    let permit = Permit(Some(active));
    Ok(pop().map(|item| (item, permit)))
}

pub(super) fn take<T>(
    allowed: usize,
    pop: impl FnOnce() -> Option<T>,
) -> Result<Option<(T, Permit<'static>)>, Blocked> {
    if !on() {
        return Ok(pop().map(|item| (item, Permit(None))));
    }
    let limit = allowed.min(recent(Instant::now()).ok_or(Blocked::Refresh)?);
    reserve(&ACTIVE, limit, pop)
}

thread_local! {
    static DEFERRED: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn defer() -> windows::core::Error {
    DEFERRED.set(true);
    super::guard::stop();
    windows::core::Error::from(windows::Win32::Foundation::E_ABORT)
}

pub(super) fn deferred() -> bool {
    DEFERRED.get()
}

pub(super) fn take_deferred() -> bool {
    DEFERRED.replace(false)
}
