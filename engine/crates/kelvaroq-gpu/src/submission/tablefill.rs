// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub(super) mod plan;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Described {
    #[default]
    None,
    Transient(u64),
    Persistent(u32),
}

pub(crate) const SRV: u32 = 0;
pub(crate) const UAV: u32 = 1;
pub(crate) const CBV: u32 = 2;
pub(crate) const CLASS_SHIFT: u32 = 16;
pub(crate) const INDEX: u32 = 0xFFFF;

thread_local! {
    static LAST_FILL: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

pub fn filled(table: u64, layout: u64) {
    add(N::Fills, 1);
    if layout != 0 {
        let [a, b] = unsafe { [((layout + 10) as *const u8).read(), ((layout + 12) as *const u8).read()] };
        if a | b != 0 {
            add(N::OddLayouts, 1);
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                tracing::warn!(
                    layout = format_args!("{layout:#x}"),
                    "descriptor tables: a transient table's layout has bytes +10 or +12 set, which its fill does not read \
                     (said once; counted)"
                )
            });
        }
    }
    LAST_FILL.set((table, layout));
}

pub(crate) fn noted(table: u64) -> Option<u64> {
    let (at, layout) = LAST_FILL.get();
    (at == table && layout != 0).then(|| {
        LAST_FILL.set((0, 0));
        layout
    })
}

pub(crate) fn unfilled(table: u64) -> Described {
    load_persistent().and_then(|p| p.at(table)).map_or(Described::None, Described::Persistent)
}

pub(crate) fn entries(described: Described, out: &mut Vec<u32>) -> Option<u32> {
    entries_with(described, out, plan::enabled())
}

pub(super) fn entries_with(described: Described, out: &mut Vec<u32>, planned: bool) -> Option<u32> {
    let (layout, persistent) = match described {
        Described::None => return None,
        Described::Transient(layout) => (layout, false),
        Described::Persistent(i) => (*load_persistent()?.layouts.get(i as usize)?, true),
    };
    if layout == 0 {
        return None;
    }
    let byte = |at: u64| -> u32 { u32::from(unsafe { ((layout + at) as *const u8).read() }) };
    let count = u32::from(unsafe { ((layout + 8) as *const u16).read_unaligned() });
    let runs = if persistent {
        [(SRV, byte(10) + byte(11)), (UAV, byte(12) + byte(13)), (CBV, byte(15))]
    } else {
        [(SRV, byte(11)), (UAV, byte(13)), (CBV, byte(15))]
    };
    if planned && !persistent && plan::append(layout, count, runs, out) {
        return Some(count);
    }
    let mut at = layout + 24;
    out.reserve(runs.iter().map(|r| r.1 as usize).sum());
    for (class, n) in runs {
        for _ in 0..n {
            let word = unsafe { (at as *const u32).read_unaligned() };
            at += 4;
            let k = word >> 16 & 0x3FF;
            if k >= count {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| {
                    tracing::warn!(
                        layout = format_args!("{layout:#x}"),
                        k,
                        count,
                        "descriptor tables: a layout names an entry past the table's size; left out (said once)"
                    )
                });
                continue;
            }
            out.push(k | class << CLASS_SHIFT);
        }
    }
    Some(count)
}

static OBJECT_LOCATION: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];

pub fn persistent_tables(array: usize, count: usize, made: usize, layout_at: usize, table_at: usize) {
    for (slot, value) in OBJECT_LOCATION.iter().zip([array, count, made, layout_at, table_at]) {
        slot.store(value, Relaxed);
    }
}

struct Table {
    start: u64,
    end: u64,
    index: u32,
}

struct PersistentTables {
    tables: Vec<Table>,
    layouts: Box<[u64]>,
    writes: Box<[AtomicU64]>,
    low: u64,
    high: u64,
}

impl PersistentTables {
    fn at(&self, table: u64) -> Option<u32> {
        let i = self.tables.partition_point(|t| t.start < table);
        self.tables.get(i).filter(|t| t.start == table).map(|t| t.index)
    }
}

static PERSISTENT_TABLES: OnceLock<PersistentTables> = OnceLock::new();

fn load_persistent() -> Option<&'static PersistentTables> {
    if let Some(p) = PERSISTENT_TABLES.get() {
        return Some(p);
    }
    let [array, count, made, layout_at, table_at] = OBJECT_LOCATION.each_ref().map(|a| a.load(Relaxed));
    if array == 0 || count == 0 || made == 0 || unsafe { (made as *const u8).read_volatile() } == 0 {
        return None;
    }
    let mut tables = Vec::with_capacity(count);
    let mut layouts = vec![0u64; count].into_boxed_slice();
    for i in 0..count {
        let object = unsafe { ((array + 8 * i) as *const usize).read_volatile() };
        if object == 0 {
            continue;
        }
        let (layout, start) = unsafe {
            (((object + layout_at) as *const u64).read() & !3, ((object + table_at) as *const u64).read())
        };
        if layout == 0 || start == 0 {
            continue;
        }
        let slots = u64::from(unsafe { ((layout + 8) as *const u16).read_unaligned() });
        layouts[i] = layout;
        tables.push(Table { start, end: start + 32 * slots, index: i as u32 });
    }
    tables.sort_by_key(|t| t.start);
    let (low, high) = (tables.first().map_or(0, |t| t.start), tables.iter().map(|t| t.end).max().unwrap_or(0));
    let writes = (0..count).map(|_| AtomicU64::new(0)).collect();
    let p = PERSISTENT_TABLES.get_or_init(|| PersistentTables { tables, layouts, writes, low, high });
    tracing::debug!(
        tables = p.tables.len(),
        "descriptor tables: the persistent ones read from the title's table objects, {:#x} to {:#x}",
        p.low,
        p.high
    );
    Some(p)
}

pub(crate) fn writes(i: u32) -> u64 {
    PERSISTENT_TABLES.get().and_then(|p| p.writes.get(i as usize)).map_or(0, |w| w.load(Relaxed))
}

pub(crate) fn written(dst: u64, len: u64) {
    let Some(p) = PERSISTENT_TABLES.get() else {
        return;
    };
    let end = dst + len;
    if end <= p.low || dst >= p.high {
        return;
    }
    let from = p.tables.partition_point(|t| t.start <= dst).saturating_sub(1);
    for t in p.tables[from..].iter().take_while(|t| t.start < end) {
        if t.end > dst {
            p.writes[t.index as usize].fetch_add(1, Relaxed);
        }
    }
}

#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum N {
    Fills,
    BuiltTransient,
    BuiltPersistent,
    Entries,
    Bytes,
    ByteViews,
    ByteViewsEvery,
    Found,
    Skipped,
    Worked,
    WorkedEntries,
    Retaken,
    Emptied,
    Opened,
    Copied,
    Carries,
    Carried,
    CarriesInPlace,
    #[cfg(feature = "diagnostics")]
    CarryCompared,
    #[cfg(feature = "diagnostics")]
    CarryDifferent,
    #[cfg(feature = "diagnostics")]
    CarrySetEnded,
    RootTables,
    RootTablesSame,
    RootViews,
    RootViewsSame,
    RootConstants,
    RootConstantsSame,
    Dropped,
    OddLayouts,
    Reshaped,
    Quick,
    Touched,
}

const COUNTER_COUNT: usize = N::Touched as usize + 1;

static GLOBAL_COUNTS: [AtomicU64; COUNTER_COUNT] = [const { AtomicU64::new(0) }; COUNTER_COUNT];

struct ThreadCounts {
    counts: [Cell<u64>; COUNTER_COUNT],
    adds: Cell<u32>,
}

thread_local! {
    static THREAD_COUNTS: ThreadCounts = const { ThreadCounts { counts: [const { Cell::new(0) }; COUNTER_COUNT], adds: Cell::new(0) } };
}

const FLUSH_EVERY: u32 = 256;

pub(crate) fn add(n: N, by: u64) {
    if matches!(n, N::Dropped | N::OddLayouts | N::Reshaped) {
        GLOBAL_COUNTS[n as usize].fetch_add(by, Relaxed);
        return;
    }
    if !(cfg!(feature = "diagnostics") || crate::diag::card_time::times()) {
        return;
    }
    THREAD_COUNTS.with(|l| {
        let c = &l.counts[n as usize];
        c.set(c.get() + by);
        l.adds.set(l.adds.get() + 1);
        if l.adds.get() == FLUSH_EVERY {
            l.adds.set(0);
            for (total, mine) in GLOBAL_COUNTS.iter().zip(&l.counts) {
                match mine.replace(0) {
                    0 => {}
                    v => {
                        total.fetch_add(v, Relaxed);
                    }
                }
            }
        }
    });
}

fn per_frame_counts(seen: &Mutex<[u64; COUNTER_COUNT]>, frames: f64) -> [f64; COUNTER_COUNT] {
    let mut seen = seen.lock().unwrap_or_else(|e| e.into_inner());
    std::array::from_fn(|i| {
        let now = GLOBAL_COUNTS[i].load(Relaxed);
        let n = now.wrapping_sub(seen[i]);
        seen[i] = now;
        n as f64 / frames
    })
}

fn format_counts(v: &[f64; COUNTER_COUNT]) -> String {
    let at = |n: N| v[n as usize];
    format!(
        "{:.0} fills noted; lists built {:.0} of transient tables, {:.0} of persistent ones ({:.0} entries, {:.0} of \
         them views named by their bytes' place in the heap view; {:.1} views made of such bytes for a stage whose program \
         takes the entry as a slot alone, {:.1} of them for a program that takes every entry of the table so); binds of a standing list: {:.0} with nothing owed by the entries their stage reads ({:.0} of them with no entry of the \
         list owed: none read), {:.0} that made {:.0} entries readable; {:.0} standing lists taken again (a staged slot \
         may have moved), {:.0} with their entries' work owed again (bits emptied), {:.0} with their buffer objects' \
         entries' work owed again (a write lock on an object opened); {:.1} lists copied forward into a bind's scratch \
         chunk; {:.1} draws or dispatches dropped for a table nothing described; {:.1} fills whose layout has +10 or +12 \
         set; {:.0} transient lists built from the list of the fill before at their root slot, {:.0} entries carried \
         from it, {:.0} of those lists in its place (no word changed); root arguments at a bind, sent and not sent as \
         the host list had them: tables {:.0} and {:.0}, views {:.0} and {:.0}, blocks of constants {:.0} and {:.0}; \
         {:.1} lists built afresh for kept vectors of another length; {:.0} binds of a standing list read in place by \
         the quick path (KELVAROQ_TABLES_FAST_PATH); {:.1} standing lists built again, their \
         filled constants written since{}",
        at(N::Fills),
        at(N::BuiltTransient),
        at(N::BuiltPersistent),
        at(N::Entries),
        at(N::Bytes),
        at(N::ByteViews),
        at(N::ByteViewsEvery),
        at(N::Found),
        at(N::Skipped),
        at(N::Worked),
        at(N::WorkedEntries),
        at(N::Retaken),
        at(N::Emptied),
        at(N::Opened),
        at(N::Copied),
        at(N::Dropped),
        at(N::OddLayouts),
        at(N::Carries),
        at(N::Carried),
        at(N::CarriesInPlace),
        at(N::RootTables),
        at(N::RootTablesSame),
        at(N::RootViews),
        at(N::RootViewsSame),
        at(N::RootConstants),
        at(N::RootConstantsSame),
        at(N::Reshaped),
        at(N::Quick),
        at(N::Touched),
        format_carry_check(v),
    )
}

fn format_carry_check(_v: &[f64; COUNTER_COUNT]) -> String {
    #[cfg(feature = "diagnostics")]
    return format!(
        "; check: {:.0} carried words compared with the word a build finds, {:.3} different, {:.3} more a slot of \
         an ended set of views of per-frame memory",
        _v[N::CarryCompared as usize],
        _v[N::CarryDifferent as usize],
        _v[N::CarrySetEnded as usize],
    );
    #[cfg(not(feature = "diagnostics"))]
    String::new()
}

#[cfg(feature = "diagnostics")]
pub(crate) fn line(frames: f64) {
    static SEEN: Mutex<[u64; COUNTER_COUNT]> = Mutex::new([0; COUNTER_COUNT]);
    tracing::debug!("  descriptor tables from the title's fills per frame: {}", format_counts(&per_frame_counts(&SEEN, frames)));
}

pub(crate) fn report(frames: f64) {
    static SEEN: Mutex<[u64; COUNTER_COUNT]> = Mutex::new([0; COUNTER_COUNT]);
    tracing::info!(
        "descriptor tables from the title's fills (KELVAROQ_CARD_TIMES), per frame over {frames:.0} frames: {}",
        format_counts(&per_frame_counts(&SEEN, frames))
    );
}
