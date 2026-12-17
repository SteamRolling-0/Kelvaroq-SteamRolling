use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use windows::core::Interface;

use super::{EVACUATED, Hosted, Mips, Op, exchange, handle_of, say_evacuated, subresource};
use crate::memory::card_budget;
use crate::textures::{events::Maker, heap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::textures) enum Mode {
    Off,
    Report,
    Bounded,
}

impl Mode {
    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("0") => Self::Off,
            Some("report") => Self::Report,
            _ => Self::Bounded,
        }
    }

    fn current() -> Self {
        static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
        *MODE.get_or_init(|| {
            let mode = Self::parse(
                std::env::var("KELVAROQ_MIP_EVACUATION_BUDGET")
                    .ok()
                    .as_deref(),
            );
            tracing::info!(
                ?mode,
                "mip evacuation: budget on by default (KELVAROQ_MIP_EVACUATION_BUDGET=0 turns it off)"
            );
            mode
        })
    }
}

// Larger passes while the card is pressed (the VRAM trim's critical tier or above), so a sparse heap's room is
// given back sooner. `KELVAROQ_EVACUATION_PRESSED=0` keeps the pass limits of 16 MB and 32 moves at every tier.
fn pressed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_EVACUATION_PRESSED")
            .ok()
            .as_deref()
            .map(str::trim)
            != Some("0");
        tracing::info!(
            on,
            "mip evacuation: larger passes (48 MB, 96 moves) while the VRAM trim is at its critical tier or above \
             (KELVAROQ_EVACUATION_PRESSED=0 keeps 16 MB and 32 moves)"
        );
        on
    });
    on && card_budget::trim::tier() >= card_budget::trim::Tier::Critical
}

pub(in crate::textures) struct Pass {
    mode: Mode,
    limits: (u64, usize),
    attempts: usize,
    requested: u64,
    moves: usize,
    copied: u64,
    resume: Option<usize>,
}

impl Pass {
    pub(in crate::textures) fn new(mode: Mode) -> Self {
        Self {
            mode,
            limits: card_budget::evacuate_limits(pressed()),
            attempts: 0,
            requested: 0,
            moves: 0,
            copied: 0,
            resume: None,
        }
    }

    fn first(&self, start: usize, len: usize) -> usize {
        if self.mode == Mode::Bounded && start < len {
            start
        } else {
            0
        }
    }

    fn indices(&self, start: usize, len: usize) -> impl Iterator<Item = usize> + use<> {
        let first = self.first(start, len);
        (first..len).chain(0..first)
    }

    pub(in crate::textures) fn admit(&mut self, index: usize, bytes: u64) -> bool {
        let bounded = self.mode == Mode::Bounded;
        let (used, count) = if bounded {
            (self.requested, self.attempts)
        } else {
            (self.copied, self.moves)
        };
        if !card_budget::evacuate_fits(self.limits, used, count, bytes) {
            if bounded {
                self.resume = Some(index + usize::from(bytes > self.limits.0));
            }
            return false;
        }
        if self.mode != Mode::Off {
            self.attempts += 1;
            self.requested = self.requested.saturating_add(bytes);
        }
        true
    }

    fn moved(&mut self, bytes: u64) {
        self.moves += 1;
        self.copied += bytes;
    }

    fn finish(self, m: &mut Mips, start: Option<Instant>, scan_skipped: bool, lean: bool) {
        if let Some(next) = self.resume {
            m.evacuation_start = next;
        }
        EVACUATED[1].fetch_add(self.moves as u64, Relaxed);
        EVACUATED[2].fetch_add(self.copied, Relaxed);
        if let Some(start) = start {
            tracing::info!(
                frame = crate::submission::frame::current(),
                generated = crate::presentation::framegen::dlssfg::generated_each(),
                pending_buffers = m.buffers.len(),
                mode = ?self.mode,
                lean,
                scan_skipped,
                attempts = self.attempts,
                attempted_bytes = self.requested,
                moved = self.moves,
                copied_bytes = self.copied,
                deferred = self.resume.is_some(),
                elapsed_us = start.elapsed().as_micros() as u64,
                "mip evacuation"
            );
        }
        say_evacuated();
    }
}

fn cached_only(mode: Mode, taken: u64, kept: u64) -> bool {
    mode == Mode::Bounded && taken != 0 && taken == kept
}

pub(super) fn run(m: &mut Mips) {
    let mode = Mode::current();
    let lean = super::kept_scan::on();
    CUT_AT.store(0, Relaxed);
    let start = (mode != Mode::Off).then(Instant::now);
    let mut pass = Pass::new(mode);
    let Mips {
        slots,
        store,
        evacuation_start,
        ..
    } = m;
    let frame = crate::submission::frame::current();
    let mut kept: HashMap<usize, (u64, Vec<u64>)> = HashMap::new();
    if lean {
        for k in store.kept_pieces() {
            if let Some((heap, bytes)) = k.piece {
                let e = kept.entry(heap).or_default();
                e.0 += bytes;
                e.1.push(k.since);
            }
        }
    } else {
        for (&since, name) in &store.kept {
            if let Some((heap, bytes)) = store
                .by_name
                .get(name)
                .and_then(|s| s.hosted.made())
                .and_then(heap::piece_of)
            {
                let k = kept.entry(heap).or_default();
                k.0 += bytes;
                k.1.push(since);
            }
        }
    }
    let heaps: Vec<_> = heap::heaps_filled()
        .into_iter()
        .map(|(heap, taken, size)| {
            let bytes = kept.get(&heap).map_or(0, |k| k.0);
            (
                (heap, cached_only(mode, taken, bytes)),
                taken.saturating_sub(bytes),
                size,
            )
        })
        .collect();
    let compact = compact_on();
    let picked = if compact {
        first_aside(&heaps)
    } else {
        card_budget::evacuate_first(&heaps)
    };
    let Some((target, cached)) = picked else {
        return;
    };
    let live = heaps.iter().find(|h| h.0.0 == target).map_or(0, |h| h.1);
    EVACUATED[0].fetch_add(1, Relaxed);
    let all = heap::bytes().map_or(0, |[all, _]| all);
    EVACUATED[5].fetch_max(all, Relaxed);
    let mut dropped = 0u64;
    for since in kept.remove(&target).map(|k| k.1).unwrap_or_default() {
        if store.drop_kept(since, frame).is_some() {
            EVACUATED[3].fetch_add(1, Relaxed);
            dropped += 1;
        }
    }
    if cached {
        set_aside_if_left(compact, target, live, 0, dropped);
        pass.finish(m, start, true, lean);
        return;
    }
    let (shown, order): (_, Box<dyn Iterator<Item = usize>>) = if lean {
        let (shown, order) = candidates(slots, pass.first(*evacuation_start, slots.len()), target);
        (shown, Box::new(order.into_iter()))
    } else {
        let mut shown: HashMap<*const Hosted, u32> = HashMap::new();
        for r in slots.iter().filter_map(|s| s.record.as_ref()) {
            if let Some((_, _, h)) = &r.shown {
                *shown.entry(Arc::as_ptr(h)).or_default() += 1;
            }
        }
        (shown, Box::new(pass.indices(*evacuation_start, slots.len())))
    };
    let budget = if lean && mode == Mode::Bounded { slice() } else { None };
    let began = Instant::now();
    let mut cut = false;
    for index in order {
        if budget.is_some_and(|s| pass.attempts > 0 && began.elapsed() >= s) {
            pass.resume = Some(index);
            cut = true;
            break;
        }
        let slot = &mut slots[index];
        let generation = slot.generation;
        let Some(r) = slot.record.as_mut() else {
            continue;
        };
        let Some((first, shape, old)) = r.shown.clone() else {
            continue;
        };
        if r.loaded.is_some() || !r.changes.is_empty() || !old.ready() || !old.sent() {
            continue;
        }
        if shown.get(&Arc::as_ptr(&old)) != Some(&1) {
            continue;
        }
        let (Some(texture), Some(bytes)) = (old.made(), old.bytes()) else {
            continue;
        };
        if heap::piece_of(texture).map(|p| p.0) != Some(target) {
            continue;
        }
        if !pass.admit(index, bytes) {
            break;
        }
        let Some(new) = Hosted::for_handle(&shape) else {
            continue;
        };
        heap::drain(&[target]);
        let placed = new.texture(Maker::Thread).and_then(heap::piece_of);
        heap::drain(&[]);
        if placed.is_none_or(|p| p.0 == target) {
            EVACUATED[4].fetch_add(1, Relaxed);
            continue;
        }
        let layout = shape.layout();
        let slices = if layout.desc.dimension == kelvaroq_formats::texture::Dimension::Tex3d {
            1
        } else {
            layout.slices
        };
        let subresources: Vec<(u32, u32)> = (first..layout.desc.mips)
            .flat_map(|level| (0..slices).map(move |slice| (level, slice)))
            .filter_map(|(level, slice)| {
                Some((
                    subresource(&shape, &old, level, slice)?,
                    subresource(&shape, &new, level, slice)?,
                ))
            })
            .collect();
        if subresources.is_empty() {
            continue;
        }
        let handle = handle_of(index as u32, generation);
        exchange(
            handle,
            r,
            first,
            shape.clone(),
            new.clone(),
            vec![Op::Copy {
                from: old.clone(),
                into: new.clone(),
                subresources,
            }],
            None,
        );
        if let Some(name) = r.shown_name {
            store.release(name, &old);
            r.shown_name = store.enter(name, r.key, &new).then_some(name);
        }
        r.shown = Some((first, shape, new));
        pass.moved(bytes);
    }
    if cut {
        CUT_AT.store(frame + 1, Relaxed);
    }
    set_aside_if_left(compact, target, live, pass.moves, dropped);
    pass.finish(m, start, false, lean);
}

fn compact_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = aside::on_of(std::env::var("KELVAROQ_VRAM_COMPACT").ok().as_deref());
        tracing::info!(
            on,
            "mip evacuation: a streamed heap a pass could not empty is set aside for the next sparse ones, {} s at \
             most or until its live bytes change, and from the VRAM trim's critical tier a heap is sparse at {} % of \
             its size rather than {} % (KELVAROQ_VRAM_COMPACT: on unless 0; 0 as before)",
            aside::ASIDE_SECS,
            aside::WIDE_PCT,
            card_budget::SPARSE_PCT
        );
        on
    })
}

static ASIDE: LazyLock<Mutex<aside::Aside>> = LazyLock::new(Mutex::default);

fn seconds() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs()
}

fn first_aside(heaps: &[((usize, bool), u64, u64)]) -> Option<(usize, bool)> {
    use crate::memory::card_budget::trim::{Tier, tier};
    let pct = if tier() >= Tier::Critical {
        aside::WIDE_PCT
    } else {
        card_budget::SPARSE_PCT
    };
    let named: Vec<(usize, u64, u64)> = heaps
        .iter()
        .map(|&((heap, _), live, size)| (heap, live, size))
        .collect();
    let heap = ASIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .first(&named, pct, seconds())?;
    heaps.iter().find(|h| h.0.0 == heap).map(|h| h.0)
}

fn set_aside_if_left(compact: bool, heap: usize, live: u64, moves: usize, dropped: u64) {
    if compact && moves == 0 && dropped == 0 {
        ASIDE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_aside(heap, live, seconds());
    }
}

pub(super) fn say_aside() {
    if !compact_on() {
        return;
    }
    let (now, since) = ASIDE.lock().unwrap_or_else(|e| e.into_inner()).said();
    tracing::info!(
        "mip evacuation: streamed heaps a pass could not empty, set aside for the next sparse ones \
         (KELVAROQ_VRAM_COMPACT): {since} since the last line, {now} set aside now"
    );
}

fn candidates(slots: &[super::Slot], first: usize, target: usize) -> (HashMap<*const Hosted, u32>, Vec<usize>) {
    let inside = heap::textures_in(target);
    let mut shown: HashMap<*const Hosted, u32> = HashMap::new();
    let mut found = Vec::new();
    if inside.is_empty() {
        return (shown, found);
    }
    for (index, slot) in slots.iter().enumerate() {
        let Some((_, _, h)) = slot.record.as_ref().and_then(|r| r.shown.as_ref()) else {
            continue;
        };
        let Some(texture) = h.made() else {
            continue;
        };
        if !inside.contains(&(texture.as_raw() as usize)) {
            continue;
        }
        let n = shown.entry(Arc::as_ptr(h)).or_default();
        if *n == 0 {
            found.push(index);
        }
        *n += 1;
    }
    (shown, in_pass_order(found, first))
}

fn in_pass_order(mut found: Vec<usize>, first: usize) -> Vec<usize> {
    let split = found.partition_point(|&i| i < first);
    found.rotate_left(split);
    found
}

static CUT_AT: AtomicU64 = AtomicU64::new(0);

pub(super) fn resume_due(frame: u64) -> bool {
    let at = CUT_AT.load(Relaxed);
    at != 0 && frame >= at
}

fn slice() -> Option<std::time::Duration> {
    static SLICE: std::sync::OnceLock<Option<std::time::Duration>> = std::sync::OnceLock::new();
    *SLICE.get_or_init(|| {
        let slice = slice_of(std::env::var("KELVAROQ_EVACUATION_SLICE_US").ok().as_deref());
        tracing::info!(
            slice_us = slice.map_or(0, |s| s.as_micros() as u64),
            "mip evacuation: a pass's moves stop past their slice and resume at the next frame \
             (KELVAROQ_EVACUATION_SLICE_US, 0: no bound)"
        );
        slice
    })
}

fn slice_of(value: Option<&str>) -> Option<std::time::Duration> {
    const DEFAULT_US: u64 = 3_000;
    let us = match value.map(str::trim) {
        None | Some("") => DEFAULT_US,
        Some(v) => v.parse().unwrap_or(DEFAULT_US),
    };
    (us != 0).then(|| std::time::Duration::from_micros(us))
}

mod aside;
