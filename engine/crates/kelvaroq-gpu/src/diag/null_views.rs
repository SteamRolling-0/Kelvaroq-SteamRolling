// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use kelvaroq_tracy::{Counters, Tally};

use crate::submission::descriptor::View;

pub(crate) const TEX_NO_TRACKER_ENTRY: u8 = 1;
pub(crate) const TEX_OTHER_DESCRIPTION: u8 = 2;
pub(crate) const TEX_ADDRESS_ZERO: u8 = 3;
pub(crate) const TEX_HOST_REJECTED: u8 = 4;
pub(crate) const TEX_NOT_UPLOADED: u8 = 5;
pub(crate) const OBJECT_NO_RESOURCE: u8 = 6;
pub(crate) const OBJECT_NO_HOST_TEXTURE: u8 = 7;
pub(crate) const OBJECT_HOST_REJECTED: u8 = 8;
pub(crate) const TEX_MIP_CREATION_VIEW: u8 = 9;
const FIRST_BUFFER_REASON: u8 = crate::submission::descriptor::host::buffer_null::NO_COPY;
pub(crate) const RAW_READ_OF_STRUCTURED: u8 = crate::submission::descriptor::host::buffer_null::STRUCTURED_OFF_16;
const REASON_COUNT: usize = 21;
const REASON_LABELS: [&str; REASON_COUNT] = [
    "",
    "no entry",
    "another description",
    "no memory (address 0)",
    "refused by the host",
    "made, its texture not yet copied",
    "at an object's memory: no resource",
    "at an object's memory: no host texture",
    "at an object's memory: refused by the host",
    "a mip handle's view before its texture (its creation view)",
    "no host copy",
    "not on an element of its copy (a buffer of its own)",
    "not on an element, no buffer on the grid",
    "typeless, channels under 32 bits",
    "no elements",
    "no element inside its copy",
    "raw, refused by the host",
    "refused by the host (format, stride)",
    "unordered, copy not writable",
    "structured, not on 16 bytes (read raw)",
    "root view not on 16 bytes, its program adds no bias",
];

pub(crate) const BUILT_ON_GUEST_WRITE: u8 = 0;
pub(crate) const BUILT_FOR_DRAW: u8 = 1;
pub(crate) const BUILT_FOR_LIST: u8 = 2;
pub(crate) const BUILT_AS_ROOT: u8 = 3;
const BUILD_PATH_COUNT: usize = 4;
const BUILD_PATH_LABELS: [&str; BUILD_PATH_COUNT] = [
    "title slots as written",
    "title slots made for a draw",
    "views of lists",
    "root views",
];
static NULL_BUFFERS_BY_PATH: [Counters<REASON_COUNT>; BUILD_PATH_COUNT] = [const { Counters::new() }; BUILD_PATH_COUNT];

thread_local! {
    static LAST_NULL_REASON: Cell<u8> = const { Cell::new(0) };
    static BIND_NULL_TEXTURES: RefCell<Vec<NullTextureEntry>> = const { RefCell::new(Vec::new()) };
    static BIND_NULL_BUFFERS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static BIND_RAW_STRUCTURED: Cell<u64> = const { Cell::new(0) };
    static CURRENT_BUILD_PATH: Cell<u8> = const { Cell::new(BUILT_ON_GUEST_WRITE) };
}

struct NullTextureEntry {
    why: u8,
    slot: u8,
    offset: u32,
    view: View,
}

pub(crate) fn made(why: u8) {
    LAST_NULL_REASON.set(why);
}

pub(crate) fn count_null_buffer(why: u8) {
    LAST_NULL_REASON.set(why);
    let path = usize::from(CURRENT_BUILD_PATH.get()).min(BUILD_PATH_COUNT - 1);
    NULL_BUFFERS_BY_PATH[path].add(usize::from(why).min(REASON_COUNT - 1), 1);
}

pub(crate) fn path(path: u8) {
    CURRENT_BUILD_PATH.set(path);
}

pub(crate) fn clear() {
    LAST_NULL_REASON.set(0);
}

pub(crate) fn last_null_reason() -> u8 {
    LAST_NULL_REASON.get()
}

pub(crate) fn keep_buffer_reason(why: u8) -> u8 {
    if why >= FIRST_BUFFER_REASON { why } else { 0 }
}

pub(crate) fn label_reason(why: u8) -> &'static str {
    REASON_LABELS.get(usize::from(why)).copied().unwrap_or("an unknown reason")
}

pub(crate) fn begin_stage_bind() {
    BIND_NULL_TEXTURES.with_borrow_mut(Vec::clear);
    BIND_NULL_BUFFERS.with_borrow_mut(Vec::clear);
    BIND_RAW_STRUCTURED.set(0);
}

pub(crate) fn record_null_entry(why: u8, slot: u8, offset: u32, view: &View) {
    if why == RAW_READ_OF_STRUCTURED {
        BIND_RAW_STRUCTURED.set(BIND_RAW_STRUCTURED.get() + 1);
        return;
    }
    if why >= FIRST_BUFFER_REASON {
        BIND_NULL_BUFFERS.with_borrow_mut(|s| s.push(why));
        return;
    }
    if why == 0 || !matches!(view, View::Placed(false, r, _) if r[0] != 1) {
        return;
    }
    BIND_NULL_TEXTURES.with_borrow_mut(|s| {
        if s.len() < 64 {
            s.push(NullTextureEntry { why, slot, offset, view: view.clone() });
        }
    });
}

#[derive(Default)]
struct NullTally {
    entries: [u64; REASON_COUNT],
    binds: [u64; REASON_COUNT],
    programs: HashMap<String, [u64; REASON_COUNT]>,
    logged: u64,
    logged_by: HashMap<String, u64>,
}

static TEXTURE_TALLY: Mutex<Option<NullTally>> = Mutex::new(None);
static BUFFER_TALLY: Mutex<Option<NullTally>> = Mutex::new(None);
static RAW_STRUCTURED_BY_PROGRAM: Tally<String, u64> = Tally::new();
static NULL_ROOTS_BY_PROGRAM: Tally<String, [u64; REASON_COUNT]> = Tally::new();

pub(crate) static TYPED_BUFFER_BUILDS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
pub(crate) const TYPED_ON_ELEMENT_ALIAS: usize = 0;
pub(crate) const TYPED_ON_ELEMENT_ALIAS_12: usize = 1;
pub(crate) const TYPELESS_AS_FLOAT: usize = 2;
pub(crate) static BUFFER_VIEW_KINDS: [[AtomicU64; VIEW_KIND_COUNT]; 2] = [const { [const { AtomicU64::new(0) }; VIEW_KIND_COUNT] }; 2];
pub(crate) const VIEW_STRUCTURED_AS_RAW: usize = 0;
pub(crate) const VIEW_GUEST_RAW: usize = 4;
pub(crate) const VIEW_STRUCTURED_UNALIGNED: usize = 8;
pub(crate) const VIEW_STRUCTURED_KEPT: usize = 9;
pub(crate) const VIEW_TYPED: usize = 10;
const VIEW_KIND_COUNT: usize = 11;
const VIEW_KIND_LABELS: [&str; VIEW_KIND_COUNT] = [
    "structured as raw, shift 0",
    "structured as raw, shift 4",
    "structured as raw, shift 8",
    "structured as raw, shift 12",
    "the title's raw, shift 0",
    "the title's raw, shift 4",
    "the title's raw, shift 8",
    "the title's raw, shift 12",
    "structured, not on 16 bytes",
    "structured (stride or size)",
    "typed",
];

pub(crate) fn count_null_root(stage: &str, hash: &str) {
    let why = LAST_NULL_REASON.get();
    if why < FIRST_BUFFER_REASON {
        return;
    }
    NULL_ROOTS_BY_PROGRAM.update(format!("{stage} {hash}"), |n| n[usize::from(why).min(REASON_COUNT - 1)] += 1);
}
static STAGE_BINDS_SEEN: AtomicU64 = AtomicU64::new(0);

pub(crate) fn end(stage: &str, hash: &str) {
    STAGE_BINDS_SEEN.fetch_add(1, Relaxed);
    let mismatched = BIND_RAW_STRUCTURED.replace(0);
    if mismatched > 0 {
        RAW_STRUCTURED_BY_PROGRAM.update(format!("{stage} {hash}"), |n| *n += mismatched);
    }
    let buffers = BIND_NULL_BUFFERS.with_borrow_mut(std::mem::take);
    if !buffers.is_empty() {
        let mut t = BUFFER_TALLY.lock().unwrap_or_else(|e| e.into_inner());
        let t = t.get_or_insert_with(NullTally::default);
        let counts = t.programs.entry(format!("{stage} {hash}")).or_default();
        let mut any = [false; REASON_COUNT];
        for &why in &buffers {
            let why = usize::from(why).min(REASON_COUNT - 1);
            counts[why] += 1;
            t.entries[why] += 1;
            any[why] = true;
        }
        for (why, hit) in any.into_iter().enumerate() {
            t.binds[why] += u64::from(hit);
        }
    }
    let seen = BIND_NULL_TEXTURES.with_borrow_mut(std::mem::take);
    if seen.is_empty() {
        return;
    }
    const LOGGED_ENTRIES_MAX: u64 = 64;
    const LOGGED_PER_PROGRAM_MAX: u64 = 3;
    let program = format!("{stage} {hash}");
    let mut t = TEXTURE_TALLY.lock().unwrap_or_else(|e| e.into_inner());
    let t = t.get_or_insert_with(NullTally::default);
    let mut any = [false; REASON_COUNT];
    let counts = t.programs.entry(program.clone()).or_default();
    for s in &seen {
        let why = usize::from(s.why).min(REASON_COUNT - 1);
        counts[why] += 1;
        any[why] = true;
    }
    for (why, s) in seen.iter().map(|s| (usize::from(s.why).min(REASON_COUNT - 1), s)) {
        t.entries[why] += 1;
        let each = t.logged_by.entry(program.clone()).or_default();
        if t.logged < LOGGED_ENTRIES_MAX && *each < LOGGED_PER_PROGRAM_MAX {
            t.logged += 1;
            *each += 1;
            if let View::Placed(_, resource, desc) = &s.view {
                tracing::warn!(
                    program = %program,
                    root = s.slot,
                    offset = s.offset,
                    why = REASON_LABELS[why],
                    address = format_args!("{:#x}", u64::from(desc[10]) | u64::from(desc[11]) << 32),
                    view = ?&desc[..10],
                    resource = ?resource,
                    "placed texture view: a draw reads one made null"
                );
            }
        }
    }
    for (why, hit) in any.into_iter().enumerate() {
        t.binds[why] += u64::from(hit);
    }
}

pub(crate) fn log_null_views(frames: f64) {
    let binds = STAGE_BINDS_SEEN.swap(0, Relaxed) as f64 / frames;
    let (entries, stage_binds, mut programs) = {
        let mut t = TEXTURE_TALLY.lock().unwrap_or_else(|e| e.into_inner());
        let t = t.get_or_insert_with(NullTally::default);
        (
            std::mem::take(&mut t.entries),
            std::mem::take(&mut t.binds),
            std::mem::take(&mut t.programs).into_iter().collect::<Vec<_>>(),
        )
    };
    let by_why = |n: &[u64; REASON_COUNT], per: f64| -> String {
        (1..REASON_COUNT)
            .filter(|&i| n[i] > 0)
            .map(|i| format!("{} {:.1}", REASON_LABELS[i], n[i] as f64 / per))
            .collect::<Vec<_>>()
            .join(", ")
    };
    programs.sort_unstable_by(|a, b| b.1.iter().sum::<u64>().cmp(&a.1.iter().sum::<u64>()).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<String> = programs
        .iter()
        .take(16)
        .map(|(p, n)| format!("{p}: {}", by_why(n, frames)))
        .collect();
    tracing::debug!(
        "  placed texture views draws read as null, per frame ({binds:.0} stage binds): entries by why [{}]; stage \
         binds with one, by why [{}]; by program, most first ({} programs) [{}]",
        by_why(&entries, frames),
        by_why(&stage_binds, frames),
        programs.len(),
        top.join("; "),
    );
    let (entries, stage_binds, mut programs) = {
        let mut t = BUFFER_TALLY.lock().unwrap_or_else(|e| e.into_inner());
        let t = t.get_or_insert_with(NullTally::default);
        (
            std::mem::take(&mut t.entries),
            std::mem::take(&mut t.binds),
            std::mem::take(&mut t.programs).into_iter().collect::<Vec<_>>(),
        )
    };
    programs.sort_unstable_by(|a, b| b.1.iter().sum::<u64>().cmp(&a.1.iter().sum::<u64>()).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<String> = programs
        .iter()
        .take(16)
        .map(|(p, n)| format!("{p}: {}", by_why(n, frames)))
        .collect();
    let made = TYPED_BUFFER_BUILDS.each_ref().map(|n| n.swap(0, Relaxed) as f64 / frames);
    tracing::debug!(
        "  buffer views stages read as null, per frame: entries by why [{}]; stage binds with one, by why [{}]; by \
         program, most first ({} programs) [{}]; typed views not on an element of their copy made on a buffer on its \
         grid {:.1} ({:.1} of 12-byte elements), typeless typed views made as their float format {:.1}",
        by_why(&entries, frames),
        by_why(&stage_binds, frames),
        programs.len(),
        top.join("; "),
        made[TYPED_ON_ELEMENT_ALIAS],
        made[TYPED_ON_ELEMENT_ALIAS_12],
        made[TYPELESS_AS_FLOAT],
    );
    let mut mismatched: Vec<(String, u64)> = RAW_STRUCTURED_BY_PROGRAM.take().into_iter().collect();
    mismatched.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let entries: u64 = mismatched.iter().map(|m| m.1).sum();
    let top: Vec<String> = mismatched
        .iter()
        .take(16)
        .map(|(p, n)| format!("{p}: {:.1}", *n as f64 / frames))
        .collect();
    tracing::debug!(
        "  buffer views stages read raw through a structured view not on 16 bytes, per frame: entries {:.1}; by \
         program, most first ({} programs) [{}]",
        entries as f64 / frames,
        mismatched.len(),
        top.join("; "),
    );
    let how = |unordered: usize| -> String {
        (0..VIEW_KIND_COUNT)
            .map(|i| format!("{} {:.1}", VIEW_KIND_LABELS[i], BUFFER_VIEW_KINDS[unordered][i].swap(0, Relaxed) as f64 / frames))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (shader, unordered) = (how(0), how(1));
    let nulls: Vec<String> = (0..BUILD_PATH_COUNT)
        .map(|p| {
            let n = NULL_BUFFERS_BY_PATH[p].take_all();
            format!("{} [{}]", BUILD_PATH_LABELS[p], by_why(&n, frames))
        })
        .collect();
    let mut roots: Vec<(String, [u64; REASON_COUNT])> = NULL_ROOTS_BY_PROGRAM.take().into_iter().collect();
    roots.sort_unstable_by(|a, b| b.1.iter().sum::<u64>().cmp(&a.1.iter().sum::<u64>()).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<String> = roots
        .iter()
        .take(16)
        .map(|(p, n)| format!("{p}: {}", by_why(n, frames)))
        .collect();
    tracing::debug!(
        "  buffer views made per frame, by how: shader views [{shader}]; unordered access views [{unordered}]; made \
         null, by path and why: {}; root views made null, by program ({} programs) [{}]",
        nulls.join("; "),
        roots.len(),
        top.join("; "),
    );
}
