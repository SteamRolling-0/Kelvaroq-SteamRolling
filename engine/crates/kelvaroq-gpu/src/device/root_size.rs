// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
#[cfg(feature = "diagnostics")]
use std::collections::{BTreeMap, HashMap};
#[cfg(feature = "diagnostics")]
use std::sync::Mutex;
#[cfg(feature = "diagnostics")]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static HOOKED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "diagnostics")]
static SIZES: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
static SIZES_RECORDED: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
static SIZES_OVERWRITTEN: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "diagnostics")]
static VIEW_COUNTS: Mutex<Option<Tally>> = Mutex::new(None);

thread_local! {
    static SET: [Cell<(u64, u64, u64)>; 2] = const { [Cell::new((0, 0, 0)), Cell::new((0, 0, 0))] };
}

#[cfg(feature = "diagnostics")]
#[derive(Default)]
struct Tally {
    binds: BTreeMap<(bool, bool, u32), Binds>,
    uses: [Uses; 2],
    past: u64,
    worst: Option<(u64, u64, u64)>,
    exact: u64,
    exact_bytes: u64,
    exact_busy: u64,
    exact_us: u64,
}

#[cfg(feature = "diagnostics")]
#[derive(Default)]
struct Binds {
    sized: u64,
    unknown: u64,
    null: u64,
    by_address: u64,
}

#[cfg(feature = "diagnostics")]
#[derive(Default)]
struct Uses {
    sized: u64,
    engine: u64,
    taken: u64,
    smallest: u64,
    largest: u64,
    unknown: u64,
    unknown_taken: u64,
}

pub fn hooked() {
    HOOKED.store(true, Relaxed);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn is_hooked() -> bool {
    HOOKED.load(Relaxed)
}

pub fn learned(compute: bool, address: u64, size: u64) {
    if address == 0 {
        return;
    }
    let frame = crate::submission::frame::current();
    let before = SET.with(|set| set[usize::from(compute)].replace((address, size, frame)));
    #[cfg(feature = "diagnostics")]
    {
        SIZES_RECORDED.fetch_add(1, Relaxed);
        if before.0 != 0 {
            SIZES_OVERWRITTEN.fetch_add(1, Relaxed);
        }
        let mut sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
        sizes.get_or_insert_with(HashMap::new).insert(address, size);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = before;
}

#[cfg(feature = "diagnostics")]
fn lookup_size_by_address(address: u64) -> Option<u64> {
    let sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    sizes.as_ref()?.get(&address).copied()
}

pub(crate) fn bound(compute: bool, uav: bool, slot: u32, address: u64) -> Option<u64> {
    if !HOOKED.load(Relaxed) {
        return None;
    }
    let size = if uav || address == 0 {
        None
    } else {
        SET.with(|set| {
            let entry = &set[usize::from(compute)];
            let (at, size, frame) = entry.get();
            (at == address && crate::submission::frame::current().saturating_sub(frame) <= 1).then(|| {
                entry.set((0, 0, 0));
                size
            })
        })
        .filter(|&size| size > 0)
    };
    #[cfg(feature = "diagnostics")]
    count_bind(compute, uav, slot, address, size);
    #[cfg(not(feature = "diagnostics"))]
    let _ = slot;
    size
}

#[cfg(feature = "diagnostics")]
fn count_bind(compute: bool, uav: bool, slot: u32, address: u64, size: Option<u64>) {
    let by_address = address != 0 && size.is_none() && lookup_size_by_address(address).is_some();
    let mut tally = VIEW_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let binds = tally.get_or_insert_with(Tally::default).binds.entry((compute, uav, slot)).or_default();
    match (address, size) {
        (0, _) => binds.null += 1,
        (_, Some(_)) => binds.sized += 1,
        (_, None) => {
            binds.unknown += 1;
            binds.by_address += u64::from(by_address);
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn used(uav: bool, address: u64, size: u64, taken: u64, left: u64) {
    if !HOOKED.load(Relaxed) {
        return;
    }
    let mut tally = VIEW_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let tally = tally.get_or_insert_with(Tally::default);
    let uses = &mut tally.uses[usize::from(uav)];
    if size == 0 {
        uses.unknown += 1;
        uses.unknown_taken += taken;
        return;
    }
    if uses.sized == 0 {
        uses.smallest = size;
    }
    uses.sized += 1;
    uses.engine += size;
    uses.taken += taken;
    uses.smallest = uses.smallest.min(size);
    uses.largest = uses.largest.max(size);
    if size > left {
        tally.past += 1;
        if tally.worst.is_none_or(|(_, s, l)| size - left > s - l) {
            tally.worst = Some((address, size, left));
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn taken_exact(ranges: usize, bytes: u64, busy: u64, us: u64) {
    let mut tally = VIEW_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let tally = tally.get_or_insert_with(Tally::default);
    tally.exact += ranges as u64;
    tally.exact_bytes += bytes;
    tally.exact_busy += busy;
    tally.exact_us += us;
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if !HOOKED.load(Relaxed) {
        return;
    }
    let held = SIZES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, HashMap::len);
    let tally = VIEW_COUNTS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
    tracing::debug!(
        "  root view sizes: used, sized views by size; {:.0} a frame stored by the engine's setters, {:.1} a frame \
         stored over before a bind took them; {held} addresses seen",
        SIZES_RECORDED.swap(0, Relaxed) as f64 / frames,
        SIZES_OVERWRITTEN.swap(0, Relaxed) as f64 / frames
    );
    for ((compute, uav, slot), b) in &tally.binds {
        tracing::debug!(
            "  root view binds, {} {} slot {slot}: {:.1} a frame with a size carried from the setter on the bind's \
             thread, {:.1} without ({:.1} of them with a size by address alone), {:.1} null",
            if *compute { "compute" } else { "graphics" },
            if *uav { "UAV" } else { "SRV" },
            b.sized as f64 / frames,
            b.unknown as f64 / frames,
            b.by_address as f64 / frames,
            b.null as f64 / frames
        );
    }
    let mb = |bytes: u64| bytes as f64 / 1e6 / frames;
    for (kind, u) in ["SRV", "UAV"].iter().zip(&tally.uses) {
        tracing::debug!(
            "  root view uses, {kind}: {:.1} a frame with a size, {:.3} MB a frame by the engine's sizes \
             ({}..={} bytes) and {:.3} MB as taken; {:.1} without (fallbacks: all that is left of the buffer), \
             {:.3} MB as taken",
            u.sized as f64 / frames,
            mb(u.engine),
            u.smallest,
            u.largest,
            mb(u.taken),
            u.unknown as f64 / frames,
            mb(u.unknown_taken)
        );
    }
    tracing::debug!(
        "  root view sizes used: per frame {:.1} ranges brought up to date by size after joining, {:.3} MB copied \
         whole from title memory in {:.2} ms, {:.3} MB left alone under shader writes",
        tally.exact as f64 / frames,
        mb(tally.exact_bytes),
        tally.exact_us as f64 / 1e3 / frames,
        mb(tally.exact_busy)
    );
    match tally.worst {
        Some((address, size, left)) => tracing::debug!(
            "  root view sizes past the end of our copy of the buffer: {} uses; the furthest {size:#x} \
             bytes at {address:#x}, where {left:#x} are left",
            tally.past
        ),
        None => tracing::debug!("  root view sizes past the end of our copy of the buffer: none"),
    }
}
