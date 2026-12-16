// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};

use windows::core::Interface;

use crate::device::object::This;
use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;

use super::State;
use super::stale_slots::{Dropped, Was};

mod frame_gate;
mod order;
mod selection;
mod watch;
mod watch_stats;

pub(crate) use order::ahead as heap_refresh_ahead;
#[cfg(feature = "diagnostics")]
use selection::{joined, meets};
pub(crate) use watch::heap_watch_index;

#[cfg(feature = "diagnostics")]
pub(crate) static HEAP_VIEWS_ELSEWHERE: AtomicU64 = AtomicU64::new(0);

static GATE: frame_gate::FrameGate = frame_gate::FrameGate::new();

pub(crate) use frame_gate::GateAt;

pub(crate) struct HeapPassWait(frame_gate::PassWait);

impl HeapPassWait {
    pub(crate) fn new(due: u64, early: bool) -> HeapPassWait {
        let late = !early && frame_gate::gate_late();
        HeapPassWait(frame_gate::PassWait::new(due, late))
    }

    pub(crate) fn at(&mut self, at: GateAt) -> bool {
        self.0.at(&GATE, at)
    }
}

pub(crate) fn heap_gate_line(frames: f64) {
    frame_gate::line(frames);
    order::line(frames);
    watch_stats::line(frames);
}

pub(crate) static HEAP_BUFFER_PASSES: AtomicU64 = AtomicU64::new(0);
pub(crate) static HEAP_BUFFER_MICROS: AtomicU64 = AtomicU64::new(0);
static HEAP_SLOTS_DROPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static HEAP_PASS_VIEWS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
pub(crate) static HEAP_PASS_WHY: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
#[cfg(feature = "diagnostics")]
pub(crate) static HEAP_SWEEP_FOUND: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
#[cfg(feature = "diagnostics")]
const SWEEP_PASSES: usize = 16;

struct Picked<T = crate::memory::shadow::Shadow> {
    copy: Option<(std::sync::Arc<T>, u64, u64)>,
    watch: (u64, u64),
    entry: Option<u32>,
}

impl<T> Picked<T> {
    fn same(&self, other: &Self) -> bool {
        self.watch == other.watch
            && self.entry == other.entry
            && match (&self.copy, &other.copy) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    std::sync::Arc::ptr_eq(&a.0, &b.0) && (a.1, a.2) == (b.1, b.2)
                }
                _ => false,
            }
    }
}

type Published<T> = std::sync::Arc<[(std::sync::Arc<T>, u64, u64)]>;

struct Picks<T = crate::memory::shadow::Shadow> {
    passes: u64,
    seq: u64,
    ended: u64,
    #[cfg(feature = "diagnostics")]
    cursor: u32,
    slots: crate::host::FastMap<u32, Picked<T>>,
    by_entry: std::collections::BTreeSet<(u32, u32)>,
    by_watch: crate::host::FastMap<(u64, u64), std::collections::BTreeSet<u32>>,
    index: Option<watch::Index>,
    upkeep: watch_stats::Upkeep,
    spans: crate::host::FastMap<usize, Span<T>>,
    views: u32,
    dropped: Dropped,
    published: Option<Published<T>>,
}

impl<T> Default for Picks<T> {
    fn default() -> Self {
        Self::with_index(heap_watch_index())
    }
}

impl<T> Picks<T> {
    fn with_index(enabled: bool) -> Self {
        Picks {
            passes: 0,
            seq: 0,
            ended: 0,
            #[cfg(feature = "diagnostics")]
            cursor: 0,
            slots: Default::default(),
            by_entry: Default::default(),
            by_watch: Default::default(),
            index: enabled.then(watch::Index::new),
            upkeep: Default::default(),
            spans: Default::default(),
            views: 0,
            dropped: Default::default(),
            published: None,
        }
    }
}

struct Span<T = crate::memory::shadow::Shadow> {
    shadow: std::sync::Arc<T>,
    from: std::collections::BTreeMap<u64, u32>,
    to: std::collections::BTreeMap<u64, u32>,
}

impl<T> Span<T> {
    fn covers(&self) -> Option<(u64, u64)> {
        Some((*self.from.keys().next()?, *self.to.keys().next_back()?))
    }
}

impl<T> Picks<T> {
    fn take(&mut self, slot: u32) -> Option<Picked<T>> {
        let was = self.slots.remove(&slot)?;
        if let Some(entry) = was.entry {
            self.by_entry.remove(&(entry, slot));
        }
        if let Some((shadow, from, to)) = &was.copy {
            let key = std::sync::Arc::as_ptr(shadow) as usize;
            if let Some(span) = self.spans.get_mut(&key) {
                let covered = span.covers();
                for (ends, at) in [(&mut span.from, from), (&mut span.to, to)] {
                    if let Some(n) = ends.get_mut(at) {
                        *n -= 1;
                        if *n == 0 {
                            ends.remove(at);
                        }
                    }
                }
                if span.from.is_empty() {
                    self.spans.remove(&key);
                    self.published = None;
                } else if span.covers() != covered {
                    self.published = None;
                }
                self.views -= 1;
            }
        }
        if let Some(at) = self.by_watch.get_mut(&was.watch) {
            at.remove(&slot);
            if at.is_empty() {
                self.by_watch.remove(&was.watch);
                watch::Index::maintain(&mut self.index, &mut self.upkeep, was.watch, false);
            }
        }
        Some(was)
    }

    fn put(&mut self, slot: u32, picked: Picked<T>) {
        if let Some(entry) = picked.entry {
            self.by_entry.insert((entry, slot));
        }
        if let Some((shadow, from, to)) = &picked.copy {
            let mut made = false;
            let span = self
                .spans
                .entry(std::sync::Arc::as_ptr(shadow) as usize)
                .or_insert_with(|| {
                    made = true;
                    Span {
                        shadow: shadow.clone(),
                        from: Default::default(),
                        to: Default::default(),
                    }
                });
            let covered = span.covers();
            *span.from.entry(*from).or_default() += 1;
            *span.to.entry(*to).or_default() += 1;
            if made || span.covers() != covered {
                self.published = None;
            }
            self.views += 1;
        }
        let at = self.by_watch.entry(picked.watch).or_default();
        if at.insert(slot) && at.len() == 1 {
            watch::Index::maintain(&mut self.index, &mut self.upkeep, picked.watch, true);
        }
        self.slots.insert(slot, picked);
    }

    fn update(&mut self, slot: u32, now: Option<Picked<T>>) -> bool {
        match (self.slots.get(&slot), &now) {
            (None, None) => return false,
            (Some(was), Some(now)) if was.same(now) => return false,
            _ => {}
        }
        let _was = self.take(slot);
        if let Some(now) = now {
            self.put(slot, now);
        }
        true
    }

    fn published_spans(&mut self) -> (Published<T>, bool) {
        if let Some(kept) = &self.published {
            return (kept.clone(), false);
        }
        let made = self.spans_now();
        self.published = Some(made.clone());
        (made, true)
    }

    fn spans_now(&self) -> Published<T> {
        self.spans
            .values()
            .filter_map(|span| {
                let (from, to) = span.covers()?;
                Some((span.shadow.clone(), from, to))
            })
            .collect()
    }

    #[cfg(feature = "diagnostics")]
    fn unheard(before: Option<&Picked<T>>, alive: bool, now: Option<&Picked<T>>) -> Option<usize> {
        let had = before.and_then(|p| p.copy.as_ref());
        let has = now.and_then(|p| p.copy.as_ref());
        match (had, has) {
            (_, None) if before.is_some() && !alive => Some(0),
            (Some(_), None) => Some(1),
            (None, Some(_)) => Some(2),
            (Some(a), Some(b)) if !std::sync::Arc::ptr_eq(&a.0, &b.0) => Some(3),
            (Some(a), Some(b)) if (a.1, a.2) != (b.1, b.2) => Some(4),
            _ => None,
        }
    }
}

static KEPT: std::sync::Mutex<Option<std::collections::HashMap<usize, Picks>>> = std::sync::Mutex::new(None);

pub(crate) fn heap_gone(key: usize) -> bool {
    let gone = KEPT.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|kept| kept.remove(&key));
    gone.is_some()
}

pub(crate) fn picks_census() -> Option<[u64; 3]> {
    let kept = KEPT.try_lock().ok()?;
    let Some(kept) = kept.as_ref() else { return Some([0; 3]) };
    Some(kept.values().fold([kept.len() as u64, 0, 0], |[h, s, c], p| [h, s + p.slots.len() as u64, c + p.spans.len() as u64]))
}

impl State {
    pub(super) fn view_shifts(&mut self, list: &HostList) -> Option<u64> {
        let heap = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::submission::descriptor::heap(h as This))
            .find(|h| !h.samplers())?;
        let host = heap.host()?;
        let gpu = host.shifts_gpu()?;
        let asked = (list.id(), gpu);
        if self.heap_tables[1] == asked {
            return Some(gpu);
        }
        self.heap_tables[1] = asked;
        if let Some(buffer) = host.shifts_buffer()
            && list.first_use(buffer.as_raw() as usize)
        {
            list.keep(buffer);
        }
        Some(gpu)
    }

    pub(super) fn view_addresses(&mut self, list: &HostList) -> Option<u64> {
        let heap = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::submission::descriptor::heap(h as This))
            .find(|h| !h.samplers())?;
        let host = heap.host()?;
        let gpu = host.addresses_gpu()?;
        let asked = (list.id(), gpu);
        if self.heap_tables[2] == asked {
            return Some(gpu);
        }
        self.heap_tables[2] = asked;
        if let Some(buffer) = host.addresses_buffer()
            && list.first_use(buffer.as_raw() as usize)
        {
            list.keep(buffer);
        }
        Some(gpu)
    }

    pub(super) fn heap_buffers(&mut self, list: &HostList) -> Option<u64> {
        let _zone = kelvaroq_tracy::zone_fine!("draw: heap buffer views pass");
        let heap = self
            .heaps
            .iter()
            .filter(|&&h| h != 0)
            .map(|&h| crate::submission::descriptor::heap(h as This))
            .find(|h| !h.samplers())?;
        let host = heap.host()?;
        let gpu = host.strides_gpu()?;
        let asked = (list.id(), gpu);
        if self.heap_tables[0] == asked {
            return Some(gpu);
        }
        self.heap_tables[0] = asked;
        if !list.begin_indexed_views(gpu) {
            return Some(gpu);
        }
        if let Some(buffer) = host.strides_buffer() {
            list.keep(buffer);
        }
        let frame = crate::submission::frame::current();
        let turn = match GATE.enter(frame) {
            frame_gate::Entry::Run(turn) => turn,
            frame_gate::Entry::Passed => {
                list.heap_pass_relied(frame_gate::stamp_of(frame));
                return Some(gpu);
            }
            frame_gate::Entry::Due(stamp) => {
                list.heap_pass_due(stamp);
                list.heap_pass_relied(stamp);
                frame_gate::COUNTS[frame_gate::DUE].fetch_add(1, Ordering::Relaxed);
                return Some(gpu);
            }
        };
        list.heap_pass_ran(turn.stamp());
        let started = std::time::Instant::now();
        let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::HeapPass);
        let measure = watch_stats::enabled();
        let waiting = measure.then(std::time::Instant::now);
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let locked = waiting.map(|start| {
            let now = std::time::Instant::now();
            (now, now.duration_since(start))
        });
        let picks = kept
            .get_or_insert_with(Default::default)
            .entry(std::ptr::from_ref(host) as usize)
            .or_default();
        let seq = crate::submission::descriptor::stage::seq();
        let ended = crate::submission::descriptor::ended_count();
        let changes = crate::submission::descriptor::stage::changes_in(picks.seq, seq);
        let entries = crate::submission::descriptor::ended_in(picks.ended, ended);
        host.unmake_due();
        let mut written = host.buffer_changes();
        written.sort_unstable();
        let mut selection =
            picks.select_pass(&written, changes, entries, || host.buffer_slots(), measure);
        selection.sort();
        picks.seq = seq;
        picks.ended = ended;
        picks.passes += 1;
        #[cfg(feature = "diagnostics")]
        let named = selection.slots.len();
        #[cfg(feature = "diagnostics")]
        if !selection.all {
            let share = host.buffer_slot_count().div_ceil(SWEEP_PASSES);
            let swept = host.buffer_slots_from(picks.cursor, share);
            picks.cursor = match swept.last() {
                Some(&last) if swept.len() == share => last.saturating_add(1),
                _ => 0,
            };
            selection.sweep(swept);
        }
        static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let mut alive = !GONE.load(Ordering::Relaxed) && crate::submission::descriptor::host::device_removed().is_none();
        let mut dropped = 0;
        let lean = crate::submission::record_lean::on(crate::submission::record_lean::Piece::Heap);
        let (mut same, mut changed) = (0u64, 0u64);
        let mut next = 0;
        while let Some(&index) = selection.slots.get(next) {
            let n = next;
            next += 1;
            let handle = heap.handle(index);
            let title_wrote = written.binary_search(&index).is_ok();
            if !picks.dropped.looks_at(index, title_wrote, || {
                let view = crate::submission::descriptor::view(handle?)?;
                crate::submission::descriptor::host::buffer_held(&view).map(|(held, _)| held)
            }) {
                continue;
            }
            let _before = if lean { None } else { picks.take(index) };
            let shown = if lean { picks.slots.get(&index) } else { _before.as_ref() };
            let was = match shown.and_then(|p| p.copy.as_ref()) {
                Some((copy, ..)) if copy.window() => Was::Window,
                Some(_) => Was::Buffer,
                None => Was::Nothing,
            };
            #[cfg(feature = "diagnostics")]
            let swept = (n >= named)
                .then(|| (host.buffer_changed(index), crate::submission::descriptor::stage::seq(), crate::submission::descriptor::ended_count()));
            let view = handle.and_then(|handle| host.mirror(index, handle, true));
            let now = match (&view, handle) {
                (Some(view), Some(handle)) => {
                    if alive
                        && n % 64 == 63
                        && let Some(why) = crate::submission::descriptor::host::device_removed()
                    {
                        alive = false;
                        GONE.store(true, Ordering::Relaxed);
                        let last: Vec<String> = selection.slots[n - 63..=n]
                            .iter()
                            .filter_map(|&i| crate::submission::descriptor::view(heap.handle(i)?).map(|v| format!("{i}: {v:?}")))
                            .map(|s| s.chars().take(200).collect())
                            .collect();
                        tracing::error!(why, slot = index, "host device: removed while buffer views of the heap were made; one of: {last:#?}");
                        crate::host::log_removal_context();
                    }
                    let mut gone = None;
                    if Dropped::drops(title_wrote, was, || {
                        let (held, watch) = crate::submission::descriptor::host::buffer_held(view)?;
                        gone = Some(watch);
                        Some(held)
                    }) && let Some(watch) = gone
                        && host.unmake_stale(index, handle)
                    {
                        picks.dropped.dropped(index);
                        dropped += 1;
                        Some(Picked {
                            copy: None,
                            watch,
                            entry: crate::submission::descriptor::entry_at(handle),
                        })
                    } else {
                        crate::submission::descriptor::host::buffer_copy_watched(view).map(|(found, watch)| {
                            let copy = found.map(|((shadow, address, len), _)| {
                                #[cfg(feature = "diagnostics")]
                                if host.shows(index, &shadow.buffer) == Some(false) {
                                    HEAP_VIEWS_ELSEWHERE.fetch_add(1, Ordering::Relaxed);
                                }
                                (shadow.shared(), address, address + len)
                            });
                            Picked { copy, watch, entry: crate::submission::descriptor::entry_at(handle) }
                        })
                    }
                }
                _ => None,
            };
            #[cfg(feature = "diagnostics")]
            if let Some((written, seq_then, ended_then)) = swept
                && let before = if lean {
                    picks.slots.get(&index)
                } else {
                    _before.as_ref()
                }
                && let Some(what) = Picks::unheard(before, view.is_some(), now.as_ref())
                && !written
            {
                let watches = [before.map(|p| p.watch), now.as_ref().map(|p| p.watch)];
                let changed = crate::submission::descriptor::stage::changes_in(seq, seq_then)
                    .is_none_or(|told| {
                        let told = joined(told);
                        watches.iter().flatten().any(|watch| meets(&told, *watch))
                    });
                let released = crate::submission::descriptor::ended_in(ended, ended_then)
                    .is_none_or(|gone| {
                        before
                            .and_then(|p| p.entry)
                            .is_some_and(|entry| gone.contains(&entry))
                    });
                if !changed && !released {
                    HEAP_SWEEP_FOUND[what].fetch_add(1, Ordering::Relaxed);
                    static SAID: AtomicU64 = AtomicU64::new(0);
                    if SAID.fetch_add(1, Ordering::Relaxed) < 32 {
                        const WHAT: [&str; 5] = [
                            "its view had ended",
                            "its memory has no copy any more",
                            "its memory has a copy where it had none",
                            "its memory has another copy",
                            "its view reads another range of the same copy",
                        ];
                        let text: String =
                            view.as_ref().map(|v| format!("{v:?}")).unwrap_or_default().chars().take(200).collect();
                        tracing::warn!(
                            slot = index,
                            found = WHAT[what],
                            watched = ?before.map(|p| format!("{:#x}..{:#x}", p.watch.0, p.watch.1)),
                            entry = ?before.and_then(|p| p.entry),
                            view = %text,
                            "buffer views picked by index: the sweep found a slot changed that no event had named (the \
                             first 32 are said)"
                        );
                    }
                }
            }
            if lean {
                if picks.update(index, now) {
                    changed += 1;
                } else {
                    same += 1;
                }
            } else if let Some(now) = now {
                picks.put(index, now);
            }
            if picks.upkeep.failed {
                selection.recover(picks, next);
            }
        }
        for (count, n) in HEAP_PASS_WHY.iter().zip(selection.why) {
            count.fetch_add(n, Ordering::Relaxed);
        }
        let slots = selection.slots;
        if dropped > 0 {
            let null = picks.dropped.count();
            let total = HEAP_SLOTS_DROPPED.fetch_add(dropped, Ordering::Relaxed) + dropped;
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
                tracing::info!(
                    slots = dropped,
                    null,
                    total,
                    frame,
                    "buffer views picked by index: slots whose buffer is gone, not written since, made null rather \
                     than given a window of title memory (the first 16 passes that make any said)"
                );
            }
        }
        let views = picks.views;
        crate::memory::census_paths::indexed(|| picks.slots.values().filter_map(|p| p.copy.as_ref()));
        let spans = if lean {
            use crate::submission::record_lean::{Count, count};
            let (spans, made) = picks.published_spans();
            count(Count::HeapSame, same);
            count(Count::HeapChanged, changed);
            let spans_count = if made {
                Count::HeapSpansMade
            } else {
                Count::HeapSpansKept
            };
            count(spans_count, 1);
            spans
        } else {
            picks.spans_now()
        };
        let sample = locked.map(|(at, wait)| {
            let mut upkeep = std::mem::take(&mut picks.upkeep);
            if let Some(index) = &picks.index {
                index.sample(&mut upkeep);
            }
            (at, wait, upkeep)
        });
        drop(kept);
        let sample = sample.map(|(at, wait, upkeep)| (at.elapsed(), wait, upkeep));
        let bytes: u64 = spans.iter().map(|s| s.2 - s.1).sum();
        if !spans.is_empty() {
            list.carries_indexed_refreshes(gpu);
        }
        static WHOLE: std::sync::Mutex<Option<crate::host::FastMap<usize, u64>>> = std::sync::Mutex::new(None);
        let mut whole = WHOLE.lock().unwrap_or_else(|e| e.into_inner());
        let whole = whole.get_or_insert_with(Default::default);
        for (shadow, from, to) in spans.iter() {
            if shadow.unwatched() {
                let key = shadow.id() as usize;
                const EVERY: u64 = 1;
                match whole.get(&key) {
                    Some(&last) if frame < last + EVERY => continue,
                    _ => {
                        whole.insert(key, frame);
                    }
                }
            }
            shadow.refresh(list, *from, to - from, Ask::sized(Who::HeapViews, to - from));
        }
        order::post(turn.stamp(), &spans);
        turn.done();
        HEAP_PASS_VIEWS[0].fetch_add(slots.len() as u64, Ordering::Relaxed);
        HEAP_PASS_VIEWS[1].fetch_add(spans.len() as u64, Ordering::Relaxed);
        HEAP_BUFFER_PASSES.fetch_add(1, Ordering::Relaxed);
        let elapsed = started.elapsed();
        HEAP_BUFFER_MICROS.fetch_add(elapsed.as_micros() as u64, Ordering::Relaxed);
        if let Some((held, wait, upkeep)) = sample {
            watch_stats::pass(
                selection.search,
                upkeep,
                selection.all,
                slots.len(),
                wait,
                held,
                elapsed,
            );
        }
        static LOGGED: AtomicU64 = AtomicU64::new(0);
        let seen = LOGGED.load(Ordering::Relaxed);
        if u64::from(views) > seen + seen / 2 {
            LOGGED.store(u64::from(views), Ordering::Relaxed);
            tracing::debug!(
                slots = slots.len(),
                views,
                copies = spans.len(),
                mb = bytes >> 20,
                ms = started.elapsed().as_millis(),
                "buffer views picked by index: those of the heap made ready"
            );
        }
        Some(gpu)
    }
}
