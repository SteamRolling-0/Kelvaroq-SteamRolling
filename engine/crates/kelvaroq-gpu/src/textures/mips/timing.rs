// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use super::late;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Key {
    pub(super) handle: u64,
    pub(super) change: u64,
}

impl Key {
    // Key is ordered by handle, then change. Avoid handle + 1 at u64::MAX.
    fn for_handle(handle: u64) -> std::ops::RangeInclusive<Self> {
        Self { handle, change: 0 }..=Self { handle, change: u64::MAX }
    }
}

#[derive(Clone, Debug)]
struct Trace {
    key_handle: u64,
    key_change: u64,
    texinfo: usize,
    content: Option<(u32, u32)>,
    first: u32,
    requested: u64,
    read_begin: Option<u64>,
    read_end: Option<u64>,
    resident: Option<u64>,
    in_pc: bool,
    submission: Option<u64>,
    drawn: Option<u64>,
    draw_frame: Option<u64>,
    presented: Option<u64>,
    present_frame: Option<u64>,
}

impl Trace {
    fn new(key: Key, texinfo: usize, content: Option<(u32, u32)>, first: u32, at: u64) -> Trace {
        Trace {
            key_handle: key.handle,
            key_change: key.change,
            texinfo,
            content,
            first,
            requested: at,
            read_begin: None,
            read_end: None,
            resident: None,
            in_pc: false,
            submission: None,
            drawn: None,
            draw_frame: None,
            presented: None,
            present_frame: None,
        }
    }
}

#[derive(Default)]
struct Registry {
    traces: BTreeMap<Key, Trace>,
}

impl Registry {
    fn request(
        &mut self,
        key: Key,
        texinfo: usize,
        content: Option<(u32, u32)>,
        first: u32,
        at: u64,
    ) -> Option<Trace> {
        let std::collections::btree_map::Entry::Vacant(slot) = self.traces.entry(key) else {
            return None;
        };
        let trace = Trace::new(key, texinfo, content, first, at);
        slot.insert(trace.clone());
        Some(trace)
    }

    fn read_begin(&mut self, key: Key, at: u64) -> Option<Trace> {
        let trace = self.traces.get_mut(&key)?;
        if trace.read_begin.is_some() || trace.read_end.is_some() {
            return None;
        }
        trace.read_begin = Some(at);
        Some(trace.clone())
    }

    fn read_end(&mut self, key: Key, at: u64) -> Option<Trace> {
        let trace = self.traces.get_mut(&key)?;
        if trace.read_end.is_some() {
            return None;
        }
        trace.read_end = Some(at);
        Some(trace.clone())
    }

    fn resident(&mut self, key: Key, at: u64, submission: u64, in_pc: bool) -> Option<Trace> {
        let trace = self.traces.get_mut(&key)?;
        if trace.resident.is_some() {
            return None;
        }
        trace.resident = Some(at);
        trace.submission = Some(submission);
        trace.in_pc = in_pc;
        Some(trace.clone())
    }

    fn drawn(&mut self, handle: u64, shown_first: u32, frame: u64, at: u64) -> Option<Trace> {
        // This runs once per texture use under REGISTRY. The first eligible
        // trace in reverse change order is the newest one for this mip.
        let (_, trace) = self
            .traces
            .range_mut(Key::for_handle(handle))
            .rfind(|(_, trace)| trace.first == shown_first && trace.resident.is_some() && trace.drawn.is_none())?;
        trace.drawn = Some(at);
        trace.draw_frame = Some(frame);
        Some(trace.clone())
    }

    fn presented(&mut self, frame: u64, at: u64) -> Vec<Trace> {
        let keys: Vec<Key> = self
            .traces
            .iter()
            .filter(|(_, trace)| trace.draw_frame.is_some_and(|drawn| drawn <= frame))
            .map(|(key, _)| *key)
            .collect();
        keys.into_iter()
            .filter_map(|key| {
                let mut trace = self.traces.remove(&key)?;
                trace.presented = Some(at);
                trace.present_frame = Some(frame);
                Some(trace)
            })
            .collect()
    }

    fn release(&mut self, handle: u64) -> Vec<Trace> {
        let keys: Vec<Key> = self
            .traces
            .range(Key::for_handle(handle))
            .map(|(&key, _)| key)
            .collect();
        keys.into_iter()
            .filter_map(|key| self.traces.remove(&key))
            .collect()
    }
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    traces: BTreeMap::new(),
});
static ACTIVE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn active() -> bool {
    ACTIVE.load(Relaxed) != 0 || late::active()
}

pub(super) fn wanted(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1"))
}

struct Modes {
    verbose: bool,
    tracking: bool,
}

fn modes() -> &'static Modes {
    static MODES: OnceLock<Modes> = OnceLock::new();
    MODES.get_or_init(|| {
        let on = wanted(std::env::var("KELVAROQ_MIP_TIMING").ok().as_deref());
        if on {
            tracing::info!(
                "mip timing: request, read, residency, first draw and first present are recorded (KELVAROQ_MIP_TIMING=1)"
            );
        }
        let aggregate = late::configure();
        Modes {
            verbose: on,
            tracking: on || aggregate,
        }
    })
}

pub(crate) fn tracking() -> bool {
    modes().tracking
}

pub(super) fn enabled() -> bool {
    modes().verbose
}

pub(super) fn now() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_micros()
        .min(u128::from(u64::MAX)) as u64
}

fn offset(trace: &Trace, at: Option<u64>) -> String {
    at.map_or_else(
        || "-".into(),
        |at| at.saturating_sub(trace.requested).to_string(),
    )
}

fn say(stage: &str, trace: &Trace) {
    let content = trace
        .content
        .map_or_else(|| "-".into(), |(path, index)| format!("{path:#x}/{index}"));
    tracing::info!(
        "mip timing: {stage} handle={:#x} change={} texinfo={:#x} content={} mip={} request_us=0 read_begin_us={} read_end_us={} resident_us={} draw_us={} present_us={} pc={} submission={} draw_frame={} present_frame={}",
        trace.key_handle,
        trace.key_change,
        trace.texinfo,
        content,
        trace.first,
        offset(trace, trace.read_begin),
        offset(trace, trace.read_end),
        offset(trace, trace.resident),
        offset(trace, trace.drawn),
        offset(trace, trace.presented),
        trace.in_pc,
        trace
            .submission
            .map_or_else(|| "-".into(), |n| n.to_string()),
        trace
            .draw_frame
            .map_or_else(|| "-".into(), |n| n.to_string()),
        trace
            .present_frame
            .map_or_else(|| "-".into(), |n| n.to_string()),
    );
}

pub(crate) fn requested(
    handle: u64,
    change: u64,
    texinfo: usize,
    content: Option<(u32, u32)>,
    first: u32,
) {
    if !enabled() {
        return;
    }
    let at = now();
    let trace = REGISTRY.lock().unwrap_or_else(|e| e.into_inner()).request(
        Key { handle, change },
        texinfo,
        content,
        first,
        at,
    );
    if let Some(trace) = trace {
        ACTIVE.fetch_add(1, Relaxed);
        say("request", &trace);
    }
}

pub(crate) fn read_begin(handle: u64, change: u64) {
    if !tracking() {
        return;
    }
    let at = now();
    late::read_begin(Key { handle, change }, at);
    if !enabled() {
        return;
    }
    let trace = REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .read_begin(Key { handle, change }, at);
    if let Some(trace) = trace {
        say("read begin", &trace);
    }
}

pub(crate) fn read_end(handle: u64, change: u64) {
    if !tracking() {
        return;
    }
    let at = now();
    late::read_end(Key { handle, change }, at);
    if !enabled() {
        return;
    }
    let trace = REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .read_end(Key { handle, change }, at);
    if let Some(trace) = trace {
        say("read end", &trace);
    }
}

fn lazy_memory() -> bool {
    static LAZY: OnceLock<bool> = OnceLock::new();
    *LAZY.get_or_init(|| std::env::var("KELVAROQ_MIP_LAZY_MEMORY").as_deref() != Ok("0"))
}

pub(crate) fn resident(
    handle: u64,
    change: u64,
    submission: u64,
    object: usize,
    memory: impl FnOnce() -> bool,
) {
    late::resident(Key { handle, change }, object);
    if !enabled() {
        if !lazy_memory() {
            memory();
        }
        return;
    }
    let in_pc = memory();
    let at = now();
    let trace = REGISTRY.lock().unwrap_or_else(|e| e.into_inner()).resident(
        Key { handle, change },
        at,
        submission,
        in_pc,
    );
    if let Some(trace) = trace {
        say("resident", &trace);
    }
}

pub(crate) fn drawn(handle: u64, shown_first: u32, frame: u64, object: usize) {
    if !tracking() {
        return;
    }
    let at = now();
    late::drawn(handle, shown_first, object, frame, at);
    if !enabled() {
        return;
    }
    let trace =
        REGISTRY
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drawn(handle, shown_first, frame, at);
    if let Some(trace) = trace {
        say("first draw", &trace);
    }
}

pub(crate) fn presented(frame: u64) {
    if !tracking() {
        return;
    }
    let at = now();
    late::presented(frame, at);
    if !enabled() {
        return;
    }
    let traces = REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .presented(frame, at);
    ACTIVE.fetch_sub(traces.len() as u64, Relaxed);
    for trace in traces {
        say("first present", &trace);
    }
}

pub(crate) fn released(handle: u64) {
    late::released(handle);
    if !enabled() {
        return;
    }
    let traces = REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .release(handle);
    ACTIVE.fetch_sub(traces.len() as u64, Relaxed);
    for trace in traces {
        say("incomplete at release", &trace);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_resident_undrawn_change_wins_for_this_handle_and_mip_only() {
        let mut r = Registry::default();
        for handle in [0, 1, u64::MAX] {
            for change in [4, u64::MAX, 0, 9] {
                let key = Key { handle, change };
                r.request(key, 0, None, if change == 9 { 2 } else { 1 }, 10).unwrap();
                if change != u64::MAX {
                    r.resident(key, 11, 1, true).unwrap();
                }
                assert!(r.request(key, 0, None, 3, 12).is_none());
            }
        }
        assert!(r.drawn(2, 1, 1, 13).is_none());
        assert_eq!(r.drawn(1, 1, 2, 14).unwrap().key_change, 4);
        assert_eq!(r.drawn(1, 1, 3, 15).unwrap().key_change, 0);
        assert!(r.drawn(1, 1, 4, 16).is_none());
        r.resident(Key { handle: 1, change: u64::MAX }, 17, 2, true).unwrap();
        assert_eq!(r.drawn(1, 1, 4, 18).unwrap().key_change, u64::MAX);
        assert_eq!(r.presented(2, 19)[0].key_change, 4);
        let remaining = r.release(1);
        assert_eq!(remaining.iter().map(|t| t.key_change).collect::<Vec<_>>(), [0, 9, u64::MAX]);
        assert!(r.presented(4, 20).is_empty());
        assert_eq!(r.release(0).len(), 4);
        assert_eq!(r.drawn(u64::MAX, 2, 5, 21).unwrap().key_change, 9);
        assert_eq!(r.release(u64::MAX).len(), 4);
        assert!(r.traces.is_empty());
    }
}
