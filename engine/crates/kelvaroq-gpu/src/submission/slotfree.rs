// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

pub(crate) const FRAMES_BEFORE_RETURN: u64 = 3;

const LIMIT: usize = 65_536;

struct ParkedSlot {
    slot: u64,
    frame: u64,
    stamp: u64,
}

struct Parked {
    q: VecDeque<ParkedSlot>,
    stamped: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Pass {
    early: u64,
    waited: u64,
    looked: u64,
}

impl Parked {
    const fn new() -> Self {
        Parked { q: VecDeque::new(), stamped: 0 }
    }

    fn park(&mut self, slot: u64, frame: u64) -> usize {
        self.q.push_back(ParkedSlot { slot, frame, stamp: 0 });
        self.q.len()
    }

    fn pass(&mut self, frame: u64, started: u64, finished: u64, limit: usize, cursor: bool, ready: &mut Vec<u64>) -> Pass {
        let Parked { q, stamped } = self;
        let mut pass = Pass::default();
        let stamp = |w: &mut ParkedSlot, stamped: &mut usize| {
            if frame < w.frame + FRAMES_BEFORE_RETURN {
                return false;
            }
            w.stamp = started.max(1);
            *stamped += 1;
            true
        };
        if cursor {
            for w in q.range_mut(*stamped..) {
                pass.looked += 1;
                if !stamp(w, stamped) {
                    break;
                }
            }
        } else {
            for w in q.iter_mut() {
                pass.looked += 1;
                if w.stamp != 0 {
                    continue;
                }
                if !stamp(w, stamped) {
                    break;
                }
            }
        }
        while let Some(w) = q.front() {
            let over = q.len() > limit;
            let waiting = w.stamp == 0 || finished < w.stamp;
            if !over && waiting {
                break;
            }
            if waiting && pass.early == 0 {
                crate::host::early_slot(w.stamp, started, finished);
            }
            pass.looked += 1;
            pass.early += u64::from(over && waiting);
            pass.waited += frame.saturating_sub(w.frame);
            ready.push(w.slot);
            if w.stamp != 0 {
                *stamped -= 1;
            }
            q.pop_front();
        }
        pass
    }
}

static PARKED_SLOTS: Mutex<Parked> = Mutex::new(Parked::new());

pub(crate) static SLOT_PASSES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn cursor_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_SLOTFREE_CURSOR").ok().is_none_or(|v| v.trim() != "0");
        tracing::info!(
            "freed view slots: a pass looks {} (KELVAROQ_SLOTFREE_CURSOR)",
            if on { "only past the slots already stamped" } else { "at every waiting slot from the first" }
        );
        on
    })
}

static GUEST_FREE_FN: AtomicUsize = AtomicUsize::new(0);

const PARKED: usize = 0;
const RETURNED: usize = 1;
const RETURNED_EARLY: usize = 2;
const WAIT_FRAMES_TOTAL: usize = 3;
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
const NULLED_WHILE_PARKED: usize = 4;
const SLOT_COUNTER_COUNT: usize = 6;
static SLOT_COUNTERS: [AtomicU64; SLOT_COUNTER_COUNT] = [const { AtomicU64::new(0) }; SLOT_COUNTER_COUNT];
static PEAK_PARKED: AtomicU64 = AtomicU64::new(0);
static EARLY_WARNING_LOGGED: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
static PARKED_RECORDS: Mutex<Option<std::collections::HashSet<u64>>> = Mutex::new(None);

#[cfg(feature = "diagnostics")]
pub(crate) fn waits(slot: u64) -> bool {
    PARKED_RECORDS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|w| w.contains(&slot))
}

pub fn placed(push: usize) {
    GUEST_FREE_FN.store(push, Relaxed);
}

pub fn defer(slot: u64) {
    {
        let _writing = crate::submission::descriptor::writing(slot);
        unsafe { (slot as *mut u32).write_unaligned(0) };
    }
    SLOT_COUNTERS[PARKED].fetch_add(1, Relaxed);
    #[cfg(feature = "diagnostics")]
    PARKED_RECORDS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(slot);
    let frame = crate::submission::frame::current();
    {
        let mut parked = PARKED_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        let waiting = parked.park(slot, frame);
        PEAK_PARKED.fetch_max(waiting as u64, Relaxed);
    }
    send();
}

pub(crate) fn send() {
    let push = GUEST_FREE_FN.load(Relaxed);
    if push == 0 {
        return;
    }
    let frame = crate::submission::frame::current();
    let (started, finished) = (crate::host::started(), crate::host::finished());
    let cursor = cursor_on();
    let mut ready = Vec::new();
    let pass = {
        let mut parked = PARKED_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        if parked.q.is_empty() {
            return;
        }
        parked.pass(frame, started, finished, LIMIT, cursor, &mut ready)
    };
    SLOT_PASSES[0].fetch_add(1, Relaxed);
    SLOT_PASSES[1].fetch_add(pass.looked, Relaxed);
    SLOT_PASSES[2].fetch_add(ready.len() as u64, Relaxed);
    SLOT_COUNTERS[WAIT_FRAMES_TOTAL].fetch_add(pass.waited, Relaxed);
    let early = pass.early;
    if early > 0 {
        SLOT_COUNTERS[RETURNED_EARLY].fetch_add(early, Relaxed);
        if EARLY_WARNING_LOGGED.swap(1, Relaxed) == 0 {
            tracing::warn!(
                "freed view slots: more than {LIMIT} wait to go back to the title's pool; the oldest go back before \
                 their lists have finished (said once; counted in the periodic line)"
            );
        }
    }
    if ready.is_empty() {
        return;
    }
    SLOT_COUNTERS[RETURNED].fetch_add(ready.len() as u64, Relaxed);
    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    for slot in ready {
        #[cfg(feature = "diagnostics")]
        if let Some(w) = PARKED_RECORDS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            w.remove(&slot);
        }
        crate::textures::events::slot_returning(slot);
        crate::submission::descriptor::view_slot_returning(slot);
        push(slot);
    }
}

#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
pub(crate) fn nulled(handle: u64, buffer: bool, what: impl FnOnce() -> String, how: impl FnOnce() -> String) -> Option<String> {
    #[cfg(feature = "diagnostics")]
    if GUEST_FREE_FN.load(Relaxed) != 0
        && PARKED_RECORDS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|w| w.contains(&handle))
    {
        SLOT_COUNTERS[NULLED_WHILE_PARKED + usize::from(buffer)].fetch_add(1, Relaxed);
        if !buffer {
            let what = what();
            if NULLS_LOGGED.fetch_add(1, Relaxed) < NULL_LOG_BUDGET {
                tracing::trace!(
                    "freed view slots: the host slot of {handle:#x} made null while the slot is held back: it showed \
                     {what}; {} (frame {})",
                    how(),
                    crate::submission::frame::current()
                );
            }
            *NULLS_BY_VIEW.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).entry(what.clone()).or_insert(0) += 1;
            return Some(what);
        }
    }
    None
}

fn passes_line() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let seconds = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let seconds = last.map(|t| t.elapsed().as_secs_f64());
        if seconds.is_some_and(|s| s < 30.0) {
            return;
        }
        *last = Some(std::time::Instant::now());
        seconds
    };
    let [passes, looked, back] = SLOT_PASSES.each_ref().map(|c| c.swap(0, Relaxed));
    let Some(seconds) = seconds else {
        cursor_on();
        return;
    };
    let waiting = PARKED_SLOTS.lock().unwrap_or_else(|e| e.into_inner()).q.len();
    tracing::info!(
        "freed view slots over the last {seconds:.0} s: passes={passes} looked_at={looked} ({:.1} a pass) \
         given_back={back} waiting={waiting} most_waiting={} (KELVAROQ_SLOTFREE_CURSOR {})",
        if passes == 0 { 0.0 } else { looked as f64 / passes as f64 },
        PEAK_PARKED.load(Relaxed),
        if cursor_on() { "on" } else { "off" },
    );
}

pub(crate) fn frame_reset() {
    #[cfg(feature = "diagnostics")]
    {
        NULLS_LOGGED.store(0, Relaxed);
        tracing::debug!("freed view slots: the title's frame reset begins (frame {})", crate::submission::frame::current());
    }
}

#[cfg(feature = "diagnostics")]
const NULL_LOG_BUDGET: u64 = 200;
#[cfg(feature = "diagnostics")]
static NULLS_LOGGED: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
static NULLS_BY_VIEW: Mutex<Option<std::collections::HashMap<String, u64>>> = Mutex::new(None);

pub(crate) fn line(frames: f64) {
    passes_line();
    #[cfg(feature = "diagnostics")]
    {
        let c: [f64; SLOT_COUNTER_COUNT] = std::array::from_fn(|i| SLOT_COUNTERS[i].swap(0, Relaxed) as f64);
        let waiting = PARKED_SLOTS.lock().unwrap_or_else(|e| e.into_inner()).q.len();
        if c[PARKED] > 0.0 || waiting > 0 {
            tracing::debug!(
                "freed view slots per frame: {:.1} held back from the title's pool, {:.1} given back (after {:.1} frames \
                 on average), {:.2} given back early for the limit of {LIMIT} waiting (expected 0); host slots made \
                 null while their slot was held back: of texture and other views {:.2} (expected 0), of buffer views \
                 {:.2}; now {waiting} wait, the most since the start {}",
                c[PARKED] / frames,
                c[RETURNED] / frames,
                if c[RETURNED] > 0.0 { c[WAIT_FRAMES_TOTAL] / c[RETURNED] } else { 0.0 },
                c[RETURNED_EARLY] / frames,
                c[NULLED_WHILE_PARKED] / frames,
                c[NULLED_WHILE_PARKED + 1] / frames,
                PEAK_PARKED.load(Relaxed),
            );
        }
        let by = NULLS_BY_VIEW.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        if !by.is_empty() {
            let mut by: Vec<(String, u64)> = by.into_iter().collect();
            by.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let kinds = by.len();
            let most: Vec<String> = by.iter().take(16).map(|(what, n)| format!("{n} of {what}")).collect();
            tracing::debug!(
                "freed view slots: host slots of texture and other views made null while held back since the last \
                 line, by what they showed ({kinds} kinds, the 16 most): {}",
                most.join("; ")
            );
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = frames;
}
