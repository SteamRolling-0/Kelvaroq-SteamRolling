// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use kelvaroq_tracy::{Counters, Tally};

pub(crate) const BIND_COMPLETE: usize = 0;
pub(crate) const BIND_COPY_UNDRAINED: usize = 1;
pub(crate) const BIND_NEVER_COPIED: usize = 2;
pub(crate) const BIND_PAGES_MISSING: usize = 3;
pub(crate) const BIND_OBJECT_FED: usize = 4;
pub(crate) const BIND_OBJECT_PAGES_MISSING: usize = 5;
pub(crate) const LEVEL_NEVER_READ: u32 = u32::MAX;
pub(crate) const LEVEL_NONE_COMPLETE: u32 = u32::MAX - 1;

const BIND_CLAMPED: usize = 6;
const BIND_KIND_COUNT: usize = 7;
const BIND_KIND_NAMES: [&str; BIND_KIND_COUNT] = [
    "all there",
    "first copy not drained",
    "no bytes ever copied",
    "pages of a viewed level not there at its read",
    "fed",
    "fed, pages not there at its last fill",
    "viewed finer than held",
];

fn bind_lacks_bytes(kind: usize) -> bool {
    matches!(kind, BIND_NEVER_COPIED | BIND_PAGES_MISSING | BIND_OBJECT_PAGES_MISSING)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Tex {
    pub(crate) address: u64,
    pub(crate) bytes: u64,
    pub(crate) width: u64,
    pub(crate) height: u32,
    pub(crate) slices: u32,
    pub(crate) mips: u32,
    pub(crate) format: u32,
    pub(crate) registry: bool,
}

#[derive(Default)]
struct Row {
    binds: [u64; BIND_KIND_COUNT],
    viewed: (u32, u32),
    held: u32,
    present: u32,
}

static BINDS_BY_KIND: Counters<BIND_KIND_COUNT> = Counters::new();
static LACKING_TEXTURE_ROWS: Tally<Tex, Row> = Tally::new();

pub(crate) fn record_texture_bind(kind: usize, clamped: bool, tex: impl FnOnce() -> Tex, viewed: (u32, u32), held: u32, present: u32) {
    BINDS_BY_KIND.add(kind.min(BIND_KIND_COUNT - 1), 1);
    if clamped {
        BINDS_BY_KIND.add(BIND_CLAMPED, 1);
    }
    if !bind_lacks_bytes(kind) && !clamped {
        return;
    }
    let tex = tex();
    LACKING_TEXTURE_ROWS.update(tex, |row| {
        row.binds[kind.min(BIND_KIND_COUNT - 1)] += 1;
        if clamped {
            row.binds[BIND_CLAMPED] += 1;
        }
        (row.viewed, row.held, row.present) = (viewed, held, present);
    });
}

const EXPOSED_CLASS_COUNT: usize = 6;
const EXPOSED_CLASS_NAMES: [&str; EXPOSED_CLASS_COUNT] = [
    "the same texture",
    "nothing",
    "a texture, the record copied",
    "another texture",
    "the same texture at other levels in place",
    "at another address",
];
pub(crate) const SOURCE_OWN_RECORD: u8 = 0;
pub(crate) const SOURCE_COPIED_RECORD: u8 = 1;
const RECORD_SOURCE_COUNT: usize = 2;
const RECORD_SOURCE_NAMES: [&str; RECORD_SOURCE_COUNT] = ["the slot's own record (an event's)", "a record copied into it"];

static EXPOSED_REWRITES: [Counters<2>; EXPOSED_CLASS_COUNT] = [const { Counters::new() }; EXPOSED_CLASS_COUNT];
static EXPOSED_HOLDS: Counters<2> = Counters::new();
static EXPOSED_HOLDS_MOVED: Counters<2> = Counters::new();
static EXPOSED_REWRITES_MOVED: [Counters<2>; 2] = [const { Counters::new() }; 2];
static EXPOSED_EMPTY_BY_SOURCE: [Counters<2>; RECORD_SOURCE_COUNT] = [const { Counters::new() }; RECORD_SOURCE_COUNT];
static EXPOSED_WARNINGS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn record_exposed_slot(class: usize, held: bool, moved: Option<bool>, before: u8, in_flight: bool, name: impl FnOnce() -> String) {
    let i = usize::from(in_flight);
    if held {
        count_exposed(&EXPOSED_HOLDS, i);
        if moved.is_some() {
            count_exposed(&EXPOSED_HOLDS_MOVED, i);
        }
        return;
    }
    let class = class.min(EXPOSED_CLASS_COUNT - 1);
    count_exposed(&EXPOSED_REWRITES[class], i);
    if let Some(alive) = moved {
        count_exposed(&EXPOSED_REWRITES_MOVED[0], i);
        if alive {
            count_exposed(&EXPOSED_REWRITES_MOVED[1], i);
        }
    }
    if class == 1 {
        let b = usize::from(before).min(RECORD_SOURCE_COUNT - 1);
        count_exposed(&EXPOSED_EMPTY_BY_SOURCE[b], i);
    }
    if in_flight && EXPOSED_WARNINGS.fetch_add(1, Relaxed) < 16 {
        tracing::warn!(
            showed = EXPOSED_CLASS_NAMES[class],
            texture = %name(),
            "texture events: a slot was made at once to show a texture whose copy had not run, and a list of a \
             submission not finished then had bound it (a draw read the texture before its bytes)"
        );
    }
}

fn count_exposed(pair: &Counters<2>, in_flight: usize) {
    pair.add(0, 1);
    pair.add(1, in_flight as u64);
}

static SLOT_SUBMISSIONS: Tally<u64, [u64; 2]> = Tally::new();
static LIST_TABLE_BINDS: Tally<usize, Vec<u64>> = Tally::new();

pub(crate) fn record_table_bind(list: usize, handle: u64) {
    LIST_TABLE_BINDS.update(list, |v| {
        if v.last() != Some(&handle) {
            v.push(handle);
        }
    });
}

pub(crate) fn reset(list: usize) {
    LIST_TABLE_BINDS.with(|binds| binds.remove(&list));
}

pub(crate) fn stamp_list_binds(list: usize, number: u64) {
    let handles = LIST_TABLE_BINDS.with(|binds| binds.get(&list).cloned());
    let Some(handles) = handles.filter(|h| !h.is_empty()) else { return };
    SLOT_SUBMISSIONS.with(|stamps| {
        for h in handles {
            let s = stamps.entry(h).or_default();
            if s[0] != number {
                *s = [number, s[0]];
            }
        }
    });
}

pub(crate) fn in_flight(handle: u64, before: u64) -> bool {
    let finished = crate::host::finished();
    SLOT_SUBMISSIONS.with(|stamps| stamps.get(&handle).is_some_and(|s| s.iter().any(|&n| n > finished && n < before)))
}

pub(crate) fn log_texture_faults(frames: f64) {
    let per = |n: u64| n as f64 / frames;
    let b = BINDS_BY_KIND.take_all();
    let mut rows: Vec<(Tex, Row)> = LACKING_TEXTURE_ROWS.take().into_iter().collect();
    let total = |r: &Row| r.binds.iter().sum::<u64>();
    rows.sort_unstable_by(|a, b| total(&b.1).cmp(&total(&a.1)).then_with(|| a.0.address.cmp(&b.0.address)));
    let level = |l: u32| match l {
        LEVEL_NEVER_READ => "(no read copied)".to_owned(),
        LEVEL_NONE_COMPLETE => "none".to_owned(),
        l => l.to_string(),
    };
    let top: Vec<String> = rows
        .iter()
        .take(16)
        .map(|(t, r)| {
            let why: Vec<String> = (0..BIND_KIND_COUNT)
                .filter(|&k| r.binds[k] > 0 && (bind_lacks_bytes(k) || k == BIND_CLAMPED))
                .map(|k| format!("{} {:.1}", BIND_KIND_NAMES[k], per(r.binds[k])))
                .collect();
            format!(
                "{} {:#x}+{:#x} {}x{}x{} format {} levels {}: viewed {}-{}, held from {}, bytes there from {}: {}",
                if t.registry { "placed" } else { "object" },
                t.address,
                t.bytes,
                t.width,
                t.height,
                t.slices,
                t.format,
                t.mips,
                r.viewed.0,
                r.viewed.1.saturating_sub(1),
                r.held,
                level(r.present),
                why.join(", "),
            )
        })
        .collect();
    tracing::debug!(
        "  texture views stages bound lacking levels, per frame (table and list entries a stage names; programs \
         that pick textures by index are not seen): registry textures with every viewed level's bytes there {:.1}, \
         their first copy not drained at the bind (it runs before the list) {:.1}; lacking the bytes of a viewed \
         level: no bytes ever copied (uploads dropped) {:.2}, pages of a viewed level not there at the last read \
         (zeros) {:.2}; viewed from a level finer than the host texture holds (clamped, drawn coarser) {:.2}; texture \
         objects fed by the title's events {:.1}, fed with pages not there at the last fill {:.2}; by texture, most \
         bound first ({} textures) [{}]",
        per(b[BIND_COMPLETE]),
        per(b[BIND_COPY_UNDRAINED]),
        per(b[BIND_NEVER_COPIED]),
        per(b[BIND_PAGES_MISSING]),
        per(b[BIND_CLAMPED]),
        per(b[BIND_OBJECT_FED]),
        per(b[BIND_OBJECT_PAGES_MISSING]),
        rows.len(),
        top.join("; "),
    );
    let two = |a: &Counters<2>| {
        let [n, f] = a.take_all();
        format!("{:.2} ({:.2})", per(n), per(f))
    };
    let at_once: Vec<String> = (0..EXPOSED_CLASS_COUNT).map(|c| format!("{} {}", EXPOSED_CLASS_NAMES[c], two(&EXPOSED_REWRITES[c]))).collect();
    let before: Vec<String> = (0..RECORD_SOURCE_COUNT).map(|c| format!("{} {}", RECORD_SOURCE_NAMES[c], two(&EXPOSED_EMPTY_BY_SOURCE[c]))).collect();
    tracing::debug!(
        "  texture events per frame, slots made at once to show a registry texture while a list that may run before \
         its copy was unfinished (what holds do not cover), and in brackets of them those a list of a submission not \
         finished at the write had bound through a table entry (a draw read the texture before its copy; \
         programs that pick by index are not seen), by what the slot showed: [{}]; of \"another texture\", the slot's \
         old view but for its address (same description and first level: a fresh range's swap-in, held now, so \
         0) {}, of them with the old texture still in the registry {}; of \"nothing\", by whose the record is: \
         [{}]; holds begun while so exposed {} (in brackets: reads the hold kept on the old texture), of them of \
         the slot's old view but for its address {}",
        at_once.join(", "),
        two(&EXPOSED_REWRITES_MOVED[0]),
        two(&EXPOSED_REWRITES_MOVED[1]),
        before.join(", "),
        two(&EXPOSED_HOLDS),
        two(&EXPOSED_HOLDS_MOVED),
    );
}
