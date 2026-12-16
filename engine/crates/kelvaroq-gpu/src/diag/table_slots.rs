// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use kelvaroq_tracy::Counters;

use crate::submission::descriptor::{Named, View};

pub const TABLE_AT_DRAW_BIND: usize = 0;
pub const TABLE_AT_HIT_RECORD: usize = 1;
const TABLE_PLACE_NAMES: [&str; 2] = ["a draw's bind", "a hit record"];

const ENTRY_TEXTURE: usize = 0;
const ENTRY_NULL_TEXTURE: usize = 1;
const ENTRY_UNORDERED: usize = 2;
const ENTRY_BUFFER: usize = 3;
const ENTRY_CONSTANT: usize = 4;
const ENTRY_HELD_BACK: usize = 5;
const ENTRY_ENDED: usize = 6;
const ENTRY_EMPTY: usize = 7;
const ENTRY_OTHER_WORD: usize = 8;
const ENTRY_OUTSIDE_HEAP: usize = 9;
const ENTRY_KIND_NAMES: [&str; 10] = [
    "a texture view",
    "a null texture view of the title's",
    "an unordered-access view of a texture",
    "a buffer view",
    "a constant view",
    "a freed slot held back from the pool",
    "a record whose view has ended",
    "no record, first word 0",
    "no record, another first word",
    "no slot of the view heap",
];

static TABLES_PER_PLACE: Counters<2> = Counters::new();
static ENTRIES_PER_PLACE: [Counters<{ ENTRY_KIND_NAMES.len() }>; 2] = [const { Counters::new() }; 2];

type Key = (u8, usize, u16, u32, u8);

struct EntrySighting {
    frames: [u64; 2],
    times: u64,
    material: usize,
}

const MAX_KEPT_ENTRIES: usize = 1 << 16;
const MAX_FIRST_SIGHT_LINES: u64 = 80;

static NON_TEXTURE_ENTRIES: Mutex<Option<std::collections::HashMap<Key, EntrySighting>>> = Mutex::new(None);
static FIRST_SIGHT_LINES_BY_KIND: Counters<{ ENTRY_KIND_NAMES.len() }> = Counters::new();
static ENTRIES_NOT_KEPT: AtomicU64 = AtomicU64::new(0);

fn kind(handle: u64) -> (usize, String) {
    const VIEW_DIMENSION_BUFFER: u32 = 1;
    match crate::submission::descriptor::named(handle) {
        Named::Outside => (ENTRY_OUTSIDE_HEAP, String::new()),
        Named::None(_) if crate::submission::slotfree::waits(handle) => (ENTRY_HELD_BACK, String::new()),
        Named::None(0) => (ENTRY_EMPTY, String::new()),
        Named::None(word) => (ENTRY_OTHER_WORD, format!("{word:#x}")),
        Named::Ended => (ENTRY_ENDED, String::new()),
        Named::View(view) => {
            let kind = match &view {
                View::Constant(..) => ENTRY_CONSTANT,
                View::Shader(r, desc) => {
                    if view.is_buffer() || desc.is_some_and(|d| d[1] == VIEW_DIMENSION_BUFFER) {
                        ENTRY_BUFFER
                    } else if *r == 0 {
                        ENTRY_NULL_TEXTURE
                    } else {
                        ENTRY_TEXTURE
                    }
                }
                View::Unordered(_, _, desc) => {
                    if view.is_buffer() || desc.is_some_and(|d| d[1] == VIEW_DIMENSION_BUFFER) { ENTRY_BUFFER } else { ENTRY_UNORDERED }
                }
                View::Placed(unordered, resource, _) => {
                    if resource[0] == VIEW_DIMENSION_BUFFER {
                        ENTRY_BUFFER
                    } else if *unordered {
                        ENTRY_UNORDERED
                    } else {
                        ENTRY_TEXTURE
                    }
                }
                View::Sampler(_) | View::ConsoleSampler(_) => ENTRY_OTHER_WORD,
            };
            let what = if matches!(kind, ENTRY_TEXTURE | ENTRY_NULL_TEXTURE) { String::new() } else { format!("{view:?}") };
            (kind, what)
        }
    }
}

pub fn table(place: usize, material: usize, table: usize, base: u64, slots: &[u32]) {
    const RECORD_STRIDE: u64 = 32;
    TABLES_PER_PLACE.add(place, 1);
    for (entry, &slot) in slots.iter().enumerate() {
        let handle = base.wrapping_add(u64::from(slot) * RECORD_STRIDE);
        let (kind, what) = kind(handle);
        ENTRIES_PER_PLACE[place].add(kind, 1);
        if matches!(kind, ENTRY_TEXTURE | ENTRY_NULL_TEXTURE) {
            continue;
        }
        let frame = crate::submission::frame::current();
        let first = {
            let mut guard = NON_TEXTURE_ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
            let seen = guard.get_or_insert_with(Default::default);
            let key: Key = (place as u8, table, entry as u16, slot, kind as u8);
            if let Some(s) = seen.get_mut(&key) {
                s.frames[1] = frame;
                s.times += 1;
                false
            } else if seen.len() < MAX_KEPT_ENTRIES {
                seen.insert(key, EntrySighting { frames: [frame; 2], times: 1, material });
                true
            } else {
                ENTRIES_NOT_KEPT.fetch_add(1, Relaxed);
                false
            }
        };
        if first && FIRST_SIGHT_LINES_BY_KIND.bump(kind) < MAX_FIRST_SIGHT_LINES {
            tracing::debug!(
                "material tables: at {} the table at {table:#x} of material {material:#x} names, in entry {entry} of {}, \
                 slot {slot}: {}{}{what} (frame {frame})",
                TABLE_PLACE_NAMES[place],
                slots.len(),
                ENTRY_KIND_NAMES[kind],
                if what.is_empty() { "" } else { ", " },
            );
        }
    }
}

pub(crate) fn log_material_tables(frames: f64) {
    for (place, name) in TABLE_PLACE_NAMES.iter().enumerate() {
        let tables = TABLES_PER_PLACE.take(place);
        let entries = ENTRIES_PER_PLACE[place].take_all();
        if tables == 0 {
            continue;
        }
        let by: Vec<String> = entries
            .iter()
            .enumerate()
            .filter(|&(k, &n)| n != 0 && k != ENTRY_TEXTURE)
            .map(|(k, &n)| format!("{:.2} {}", n as f64 / frames, ENTRY_KIND_NAMES[k]))
            .collect();
        tracing::debug!(
            "  material tables at {name}, per frame: {:.1} tables, {:.1} entries that name a texture view; others: {}",
            tables as f64 / frames,
            entries[ENTRY_TEXTURE] as f64 / frames,
            if by.is_empty() { "none".to_owned() } else { by.join(", ") }
        );
    }
    let guard = NON_TEXTURE_ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(seen) = guard.as_ref().filter(|s| !s.is_empty()) else {
        return;
    };
    let now = crate::submission::frame::current();
    let mut count = [[0u64; 2]; ENTRY_KIND_NAMES.len()];
    for (key, s) in seen {
        count[usize::from(key.4)][0] += 1;
        count[usize::from(key.4)][1] += u64::from(now.saturating_sub(s.frames[1]) < 600);
    }
    let by: Vec<String> = count
        .iter()
        .enumerate()
        .filter(|(_, c)| c[0] != 0)
        .map(|(k, c)| format!("{} of {} ({} seen in the last 600 frames)", c[0], ENTRY_KIND_NAMES[k], c[1]))
        .collect();
    let mut long: Vec<(&Key, &EntrySighting)> =
        seen.iter().filter(|(k, _)| matches!(usize::from(k.4), ENTRY_BUFFER | ENTRY_CONSTANT | ENTRY_UNORDERED | ENTRY_HELD_BACK | ENTRY_ENDED)).collect();
    long.sort_unstable_by_key(|(k, s)| (std::cmp::Reverse(s.frames[1] - s.frames[0]), **k));
    let long: Vec<String> = long
        .iter()
        .take(8)
        .map(|(k, s)| {
            format!(
                "at {} table {:#x} of material {:#x} entry {} slot {}, {}: frames {} to {}, {} times",
                TABLE_PLACE_NAMES[usize::from(k.0)],
                k.1,
                s.material,
                k.2,
                k.3,
                ENTRY_KIND_NAMES[usize::from(k.4)],
                s.frames[0],
                s.frames[1],
                s.times
            )
        })
        .collect();
    tracing::debug!(
        "  material tables: entries that named no texture since the start: {}; {} more not kept; of a view of another \
         kind, a held-back or an ended one, the 8 seen over the most frames: {}",
        by.join(", "),
        ENTRIES_NOT_KEPT.load(Relaxed),
        if long.is_empty() { "none".to_owned() } else { long.join("; ") }
    );
}
