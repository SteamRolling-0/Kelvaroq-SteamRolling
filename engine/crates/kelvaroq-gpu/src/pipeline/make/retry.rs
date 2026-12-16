// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_OUTOFMEMORY;

use super::{HostPipeline, Pending};
use crate::pipeline::pressure;

pub(in crate::pipeline) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_PIPELINE_OOM_RETRY").ok().is_none_or(|v| v.trim() != "0");
        tracing::info!(
            on,
            "pipelines: one the host refuses for want of memory, its device live, is made again once the commit \
             has room (KELVAROQ_PIPELINE_OOM_RETRY, =0: refused for the run)"
        );
        on
    })
}

thread_local! {
    static REFUSED: Cell<bool> = const { Cell::new(false) };
    static INJECT: Cell<bool> = const { Cell::new(false) };
}

pub(in crate::pipeline) fn for_memory(error: &windows::core::Error) -> bool {
    if error.code() != E_OUTOFMEMORY || !on() || !device_live() {
        return false;
    }
    REFUSED.set(true);
    super::super::guard::stop();
    true
}

pub(in crate::pipeline) fn begin() {
    REFUSED.set(false);
}

pub(super) fn refused_for_memory() -> bool {
    REFUSED.replace(false)
}

fn device_live() -> bool {
    #[cfg(test)]
    if let Some(live) = TEST_DEVICE.with(|d| {
        d.borrow()
            .as_ref()
            .map(|d| unsafe { d.GetDeviceRemovedReason() }.is_ok())
    }) {
        return live;
    }
    crate::host::host().is_some_and(|h| unsafe { h.device.GetDeviceRemovedReason() }.is_ok())
}

#[cfg(test)]
type TestDevice = Option<windows::Win32::Graphics::Direct3D12::ID3D12Device>;

#[cfg(test)]
thread_local! {
    static TEST_DEVICE: std::cell::RefCell<TestDevice> = const { std::cell::RefCell::new(None) };
}

fn inject_at() -> Option<u64> {
    static AT: OnceLock<Option<u64>> = OnceLock::new();
    *AT.get_or_init(|| {
        let value = std::env::var("KELVAROQ_PIPELINE_OOM_TEST").ok();
        let at = value
            .and_then(|v| v.trim().parse().ok())
            .filter(|&n: &u64| n > 0);
        if let Some(n) = at {
            tracing::warn!(
                n,
                "pipelines: making {n} of a used pipeline is refused for want of memory, once \
                 (KELVAROQ_PIPELINE_OOM_TEST)"
            );
        }
        at
    })
}

pub(super) struct Injection(bool);

impl Injection {
    pub(super) fn begin(used: bool) -> Injection {
        static SEEN: AtomicU64 = AtomicU64::new(0);
        let on = used && inject_at().is_some_and(|n| SEEN.fetch_add(1, Relaxed) + 1 == n);
        if on {
            INJECT.set(true);
        }
        Injection(on)
    }

    pub(super) fn on(&self) -> bool {
        self.0
    }
}

impl Drop for Injection {
    fn drop(&mut self) {
        if self.0 {
            INJECT.set(false);
        }
    }
}

pub(in crate::pipeline) fn injected() -> Option<windows::core::Error> {
    if INJECT.get() {
        return Some(windows::core::Error::new(
            E_OUTOFMEMORY,
            "refused for want of memory by KELVAROQ_PIPELINE_OOM_TEST",
        ));
    }
    held_back(commit_margin_mb()).then(|| {
        HELD_BACK.fetch_add(1, Relaxed);
        windows::core::Error::new(
            E_OUTOFMEMORY,
            "held back in the commit's emergency (KELVAROQ_PIPELINE_EMERGENCY_HOLD)",
        )
    })
}

pub(crate) const EMERGENCY_MB: u64 = 768;

fn hold_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_PIPELINE_EMERGENCY_HOLD").map_or(true, |v| v.trim() != "0"))
}

pub(in crate::pipeline) fn held_back(margin_mb: u64) -> bool {
    margin_mb < EMERGENCY_MB && hold_on()
}

static HELD_BACK: AtomicU64 = AtomicU64::new(0);

pub(crate) const COMPILE_MB: u64 = 384;

fn slots_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_PIPELINE_COMMIT_SLOTS").map_or(true, |v| v.trim() != "0"))
}

pub(in crate::pipeline) fn slots_for(margin_mb: u64, limit_mb: u64) -> u64 {
    let threshold = crate::memory::commit::margin_threshold_mb(limit_mb);
    if threshold == 0 || margin_mb >= threshold {
        return u64::MAX;
    }
    compile_slots(margin_mb)
}

fn compile_slots(free_mb: u64) -> u64 {
    (free_mb.saturating_sub(EMERGENCY_MB) / COMPILE_MB).max(1)
}

fn must_wait(in_flight: u64, margin_mb: u64, limit_mb: u64, ram_mb: Option<u64>) -> bool {
    let slots = slots_for(margin_mb, limit_mb);
    in_flight >= ram_mb.map_or(slots, |free| slots.min(compile_slots(free)))
}

static IN_FLIGHT: Mutex<u64> = Mutex::new(0);
static SLOT_FREED: Condvar = Condvar::new();
static SLOT_WAITS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static LAST_BEGUN: Mutex<Option<(String, Instant)>> = Mutex::new(None);

thread_local! {
    static IN_SLOT: Cell<bool> = const { Cell::new(false) };
}

pub(in crate::pipeline) struct Slot(bool);

impl Drop for Slot {
    fn drop(&mut self) {
        if !self.0 {
            return;
        }
        IN_SLOT.set(false);
        let mut n = IN_FLIGHT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *n = n.saturating_sub(1);
        drop(n);
        SLOT_FREED.notify_all();
    }
}

fn slot(name: &str) -> Slot {
    if !slots_on() || IN_SLOT.get() {
        return Slot(false);
    }
    let began = Instant::now();
    let mut waited = false;
    let mut n = IN_FLIGHT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    while *n > 0 && {
        let r = crate::memory::commit::room();
        let ram = crate::memory::commit::physical_budgets_on().then_some(r.available_mb);
        must_wait(*n, r.margin_mb, r.limit_mb, ram)
    } {
        waited = true;
        n = SLOT_FREED
            .wait_timeout(n, Duration::from_millis(50))
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
    *n += 1;
    drop(n);
    IN_SLOT.set(true);
    if waited {
        SLOT_WAITS[0].fetch_add(1, Relaxed);
        SLOT_WAITS[1].fetch_add(began.elapsed().as_millis() as u64, Relaxed);
    }
    *LAST_BEGUN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((name.to_owned(), Instant::now()));
    Slot(true)
}

pub(in crate::pipeline) fn driver_slot(name: &str) -> windows::core::Result<Slot> {
    let Some(limit) = pressure::driver_limit() else {
        return Ok(slot(name));
    };
    if limit == 0 {
        return Err(pressure::defer());
    }
    if IN_SLOT.get() {
        return Ok(Slot(false));
    }
    let r = crate::memory::commit::room();
    let ram = crate::memory::commit::physical_budgets_on().then_some(r.available_mb);
    let mut n = IN_FLIGHT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *n >= limit as u64 || (slots_on() && must_wait(*n, r.margin_mb, r.limit_mb, ram)) {
        return Err(pressure::defer());
    }
    *n += 1;
    drop(n);
    IN_SLOT.set(true);
    *LAST_BEGUN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some((name.to_owned(), Instant::now()));
    Ok(Slot(true))
}

pub(crate) fn slot_counts() -> (u64, u64, u64, Option<(String, u64)>) {
    let n = *IN_FLIGHT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let last = LAST_BEGUN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map(|(name, at)| (name.clone(), at.elapsed().as_millis() as u64));
    (n, SLOT_WAITS[0].load(Relaxed), SLOT_WAITS[1].load(Relaxed), last)
}

pub(crate) fn held_back_counts() -> (u64, u64) {
    (HELD_BACK.load(Relaxed), COUNTS[DROPPED].load(Relaxed))
}

fn commit_margin_mb() -> u64 {
    crate::memory::commit::room().margin_mb
}

static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const REFUSED_N: usize = 0;
const ASKED: usize = 1;
const MADE: usize = 2;
const REFUSED_AGAIN: usize = 3;
const GAVE_UP: usize = 4;
const DROPPED: usize = 5;
const SERVED: usize = 6;

static ANY: AtomicBool = AtomicBool::new(false);
static KEYS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub(super) fn after_refusal(p: &Pending, refused: bool, injected: bool) {
    if !refused && !injected {
        return;
    }
    COUNTS[REFUSED_N].fetch_add(1, Relaxed);
    KEYS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashSet::new)
        .insert(p.key.clone());
    ANY.store(true, Relaxed);
    let asked = refused && retrier().is_some_and(|r| r.ask(&p.key));
    tracing::warn!(
        key = %p.key,
        injected,
        asked_again = asked,
        commit_margin_mb = margin_mb(),
        "pipelines: the host refused a pipeline for want of memory, its device live; {}",
        if asked {
            "it is made again once the commit has room, its draws and dispatches dropped until then"
        } else {
            "it stays refused for the run (KELVAROQ_PIPELINE_OOM_RETRY=0, the run's cap, or a removed device)"
        }
    );
}

pub(super) fn made_again(p: &Pending) -> Option<&HostPipeline> {
    if let Some(made) = p.retried.get() {
        COUNTS[SERVED].fetch_add(1, Relaxed);
        return Some(&**made);
    }
    if ANY.load(Relaxed)
        && KEYS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|k| k.contains(&p.key))
    {
        COUNTS[DROPPED].fetch_add(1, Relaxed);
    }
    None
}

pub(in crate::pipeline) fn say_soon() {
    if !ANY.load(Relaxed) {
        return;
    }
    static SAID: Mutex<(Option<Instant>, [u64; 7])> = Mutex::new((None, [0; 7]));
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let now: [u64; 7] = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
    if now == said.1
        || said
            .0
            .is_some_and(|at| at.elapsed() < Duration::from_secs(10))
    {
        return;
    }
    *said = (Some(Instant::now()), now);
    drop(said);
    tracing::info!(
        refused = now[REFUSED_N],
        asked_again = now[ASKED],
        made_again = now[MADE],
        refused_again = now[REFUSED_AGAIN],
        given_up = now[GAVE_UP],
        dropped_while_refused = now[DROPPED],
        served_once_made_again = now[SERVED],
        "pipelines refused for want of memory since the start: refused, asked again, made again, refused again \
         for another reason, given up; their draws and dispatches dropped while refused, and served once made again"
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Attempt {
    Made,
    ForMemory,
    Refused,
}

#[derive(Clone, Copy)]
struct Rules {
    delay: Duration,
    gap: Duration,
    poll: Duration,
    most: u64,
    tries: u32,
}

const RULES: Rules = Rules {
    delay: Duration::from_secs(2),
    gap: Duration::from_millis(500),
    poll: Duration::from_millis(250),
    most: 64,
    tries: 3,
};

const ROOM_MB: u64 = 1024;

struct Ask {
    key: String,
    due: Instant,
    tries: u32,
    asked: Instant,
    room_since: Option<Instant>,
}

struct State {
    asks: Vec<Ask>,
    taken: u64,
}

type Remake = Box<dyn Fn(&str) -> Attempt + Send + Sync>;
type Check = Box<dyn Fn() -> bool + Send + Sync>;

pub(super) struct Retrier {
    rules: Rules,
    state: Mutex<State>,
    wake: Condvar,
    remake: Remake,
    room: Check,
    live: Check,
}

impl Retrier {
    fn start(rules: Rules, remake: Remake, room: Check, live: Check) -> Option<&'static Retrier> {
        let retrier: &'static Retrier = Box::leak(Box::new(Retrier {
            rules,
            state: Mutex::new(State {
                asks: Vec::new(),
                taken: 0,
            }),
            wake: Condvar::new(),
            remake,
            room,
            live,
        }));
        match std::thread::Builder::new()
            .name("kelvaroq-pipeline-retry".into())
            .spawn(|| retrier.run())
        {
            Ok(_) => Some(retrier),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "pipelines: no thread to make again those refused for want of memory"
                );
                None
            }
        }
    }

    pub(super) fn ask(&self, key: &str) -> bool {
        if !(self.live)() {
            return false;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.asks.iter().any(|a| a.key == key) {
            return false;
        }
        if state.taken >= self.rules.most {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(
                    most = self.rules.most,
                    "pipelines: the run's cap on pipelines made again after a refusal for want of memory is \
                     reached; the next ones stay refused"
                );
            });
            return false;
        }
        state.taken += 1;
        let now = Instant::now();
        state.asks.push(Ask {
            key: key.to_owned(),
            due: now + self.rules.delay,
            tries: 0,
            asked: now,
            room_since: None,
        });
        COUNTS[ASKED].fetch_add(1, Relaxed);
        self.wake.notify_one();
        true
    }

    fn run(&'static self) {
        let mut next = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if state.asks.is_empty() {
                state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            if !(self.live)() {
                let n = state.asks.len() as u64;
                state.asks.clear();
                COUNTS[GAVE_UP].fetch_add(n, Relaxed);
                tracing::info!(
                    n,
                    "pipelines: the device is removed, none of those refused for want of memory is made again"
                );
                continue;
            }
            let now = Instant::now();
            let due = state
                .asks
                .iter()
                .map(|a| a.due)
                .min()
                .unwrap_or(now)
                .max(next);
            if due > now {
                state = self
                    .wake
                    .wait_timeout(state, due - now)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            }
            if !(self.room)() {
                for a in &mut state.asks {
                    a.room_since = None;
                }
                state = self
                    .wake
                    .wait_timeout(state, self.rules.poll)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            }
            drop(state);
            let limit = pressure::limit();
            state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            for a in state.asks.iter_mut().filter(|a| a.due <= now) {
                a.room_since.get_or_insert(now);
            }
            let Some(at) = (0..state.asks.len())
                .filter(|&i| state.asks[i].due <= now)
                .min_by_key(|&i| state.asks[i].due)
            else {
                continue;
            };
            let Ok(Some((ask, permit))) =
                pressure::take(limit, || Some(state.asks.swap_remove(at)))
            else {
                state = self
                    .wake
                    .wait_timeout(state, self.rules.poll)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            };
            drop(state);
            let attempt = (self.remake)(&ask.key);
            drop(permit);
            let ended = Instant::now();
            next = ended + self.rules.gap;
            let tries = ask.tries + 1;
            let room_ms = ask
                .room_since
                .map_or(0, |t| ended.duration_since(t).as_millis() as u64);
            state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if pressure::take_deferred() {
                state.asks.push(Ask {
                    due: next,
                    room_since: None,
                    ..ask
                });
                continue;
            }
            let since_refused = ended.duration_since(ask.asked).as_secs_f64();
            match attempt {
                Attempt::Made => {
                    COUNTS[MADE].fetch_add(1, Relaxed);
                    tracing::info!(
                        key = %ask.key,
                        tries,
                        s_since_refused = format_args!("{since_refused:.1}"),
                        ms_since_room = room_ms,
                        commit_margin_mb = margin_mb(),
                        "pipelines: a pipeline the host refused for want of memory is made again, and \
                         served from now on"
                    );
                }
                Attempt::ForMemory if tries < self.rules.tries => {
                    let due = ended + self.rules.delay * 2u32.pow(tries);
                    state.asks.push(Ask {
                        due,
                        tries,
                        room_since: None,
                        ..ask
                    });
                }
                Attempt::ForMemory => {
                    COUNTS[GAVE_UP].fetch_add(1, Relaxed);
                    tracing::warn!(
                        key = %ask.key,
                        tries,
                        "pipelines: refused for want of memory at each attempt, it stays refused for the run"
                    );
                }
                Attempt::Refused => {
                    COUNTS[REFUSED_AGAIN].fetch_add(1, Relaxed);
                    tracing::warn!(
                        key = %ask.key,
                        tries,
                        "pipelines: made again after a refusal for want of memory, the host refused it for \
                         another reason; it stays refused for the run"
                    );
                }
            }
        }
    }
}

fn retrier() -> Option<&'static Retrier> {
    static RETRIER: OnceLock<Option<&'static Retrier>> = OnceLock::new();
    *RETRIER.get_or_init(|| {
        if !on() {
            return None;
        }
        Retrier::start(RULES, Box::new(remake), Box::new(room), Box::new(live))
    })
}

fn remake(key: &str) -> Attempt {
    let Some(p) = super::SHARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|s| s.get(key).cloned())
    else {
        return Attempt::Refused;
    };
    if p.retried.get().is_some() {
        return Attempt::Made;
    }
    super::BUSY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let made = match &p.base {
        None => HostPipeline::with_replacements(&p.shaders, p.graphics.as_deref(), false).ok(),
        Some(base) => HostPipeline::with_replacements(&p.shaders, base.graphics.as_deref(), true).ok(),
    };
    super::BUSY.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    let for_memory = refused_for_memory();
    match made {
        Some(made) => {
            let _ = p.retried.set(Box::new(made));
            Attempt::Made
        }
        None if for_memory => Attempt::ForMemory,
        None => Attempt::Refused,
    }
}

fn room() -> bool {
    margin_mb() >= ROOM_MB
        && super::super::guard::card_cap().is_none_or(|c| (super::making_now() as usize) < c.cap)
}

fn live() -> bool {
    !super::STOPPING.load(std::sync::atomic::Ordering::Acquire) && device_live()
}

fn margin_mb() -> u64 {
    commit_margin_mb()
}
