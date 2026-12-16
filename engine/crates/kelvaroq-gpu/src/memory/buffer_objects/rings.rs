// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::Object;
use crate::memory::wc_heap::final_ranges::RingWatch;
use crate::diag::title_writers::{DEPTH, chain_text, title_chain, title_chain_within};

static WATCH: OnceLock<RingWatch> = OnceLock::new();

pub(crate) fn watch(watch: RingWatch) {
    tracing::debug!(
        tls_index = ?watch.tls_index,
        flags_at = format_args!("{:#x}", watch.flags_at),
        flags_mask = format_args!("{:#x}", watch.flags_mask),
        live_counter = format_args!("{:#x}", watch.live_counter),
        snapshot_counter = format_args!("{:#x}", watch.snapshot_counter),
        "buffer objects: the watched rings' thread state is read from the title's TLS block in this slot of the TLS \
         array, and from these counters (diagnostics)"
    );
    let _ = WATCH.set(watch);
}

pub(crate) fn in_title(frame: u64) -> Option<bool> {
    let w = WATCH.get()?;
    static TITLE: OnceLock<usize> = OnceLock::new();
    let title = *TITLE.get_or_init(|| crate::diag::title_writers::module_of(w.live_counter));
    (title != 0).then(|| frame != 0 && crate::diag::title_writers::module_of(frame as usize) == title)
}

pub(crate) fn chain_words(chain: &[u64; DEPTH]) -> String {
    if chain[0] == 0 {
        "(no frame outside the layer)".to_owned()
    } else if in_title(chain[0]) == Some(false) {
        format!("(nearest frame not the title's) {}", chain_text(chain))
    } else {
        chain_text(chain)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct State {
    flags: Option<u8>,
    live: Option<u32>,
    snapshot: Option<u32>,
}

fn read<T: Copy>(at: usize) -> Option<T> {
    (at != 0).then(|| unsafe { (at as *const T).read_unaligned() })
}

fn state() -> State {
    let Some(w) = WATCH.get() else { return State::default() };
    let flags = w.tls_index.and_then(|index| {
        let array = tls_array();
        if array == 0 {
            return None;
        }
        let block: usize = read(array + 8 * index as usize)?;
        if block == 0 {
            return None;
        }
        read::<u8>(block + w.flags_at).map(|b| b & w.flags_mask)
    });
    let live = read::<u32>(w.live_counter);
    let snapshot = read::<usize>(w.snapshot_counter).and_then(read::<u32>);
    State { flags, live, snapshot }
}

#[cfg(target_arch = "x86_64")]
fn tls_array() -> usize {
    let array: usize;
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    array
}

#[cfg(not(target_arch = "x86_64"))]
fn tls_array() -> usize {
    0
}

fn flags_words(flags: Option<u8>) -> String {
    match flags {
        Some(f) => format!("flags {f:#x}"),
        None => "no title TLS block".to_owned(),
    }
}

fn number(n: Option<u32>) -> String {
    n.map_or_else(|| "?".to_owned(), |n| n.to_string())
}

fn counter_words(counter: Option<u64>) -> String {
    counter.map_or_else(|| "?".to_owned(), |c| format!("{} (advanced at frame {})", c as u32, c >> 32))
}

#[derive(Clone, Copy)]
struct Open {
    state: State,
    counter: u64,
}

struct Ring {
    name: usize,
    ring: usize,
    members: [usize; 3],
    count: u8,
    opens: [Option<Open>; 3],
}

static RINGS: Mutex<Vec<Ring>> = Mutex::new(Vec::new());
static OPENS: Mutex<Option<HashMap<(usize, Option<u8>, bool), u64>>> = Mutex::new(None);
type UseKey = (usize, Option<Option<u8>>, Option<u8>, bool);
static USES: Mutex<Option<HashMap<UseKey, u64>>> = Mutex::new(None);

const SAY: u64 = 4;

fn ring_words(name: usize) -> String {
    format!("title+{name:#x}")
}

pub(crate) fn opened(name: usize, ring: usize, member: Option<u8>, members: [usize; 3], count: u8, counter: u64) {
    let state = state();
    let same = state.live.is_some() && state.live == state.snapshot;
    {
        let mut rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
        let at = match rings.iter().position(|r| r.name == name) {
            Some(at) => at,
            None => {
                rings.push(Ring { name, ring, members, count, opens: [None; 3] });
                rings.len() - 1
            }
        };
        let r = &mut rings[at];
        if r.members != members {
            r.opens = [None; 3];
        }
        (r.ring, r.members, r.count) = (ring, members, count);
        if let Some(m) = member {
            r.opens[m as usize] = Some(Open { state, counter });
        }
    }
    let times = {
        let mut opens = OPENS.lock().unwrap_or_else(|e| e.into_inner());
        let n = opens.get_or_insert_with(HashMap::new).entry((name, state.flags, same)).or_default();
        *n += 1;
        *n
    };
    if times <= SAY {
        let chain = title_chain();
        tracing::debug!(
            ring = ring_words(name),
            member = member.map_or_else(|| "?".to_owned(), |m| m.to_string()),
            member_memory = format_args!("{:#x}", member.map_or(0, |m| members[m as usize])),
            thread = flags_words(state.flags),
            live = number(state.live),
            snapshot = number(state.snapshot),
            ring_counter = counter_words(Some(counter)),
            opened_by = chain_words(&chain),
            "buffer objects: a write lock on a watched ring opened (the first {SAY} of each ring, thread flags and live \
             == snapshot; counted)"
        );
    }
}

pub(crate) fn used(object: &Object, address: u64, asked: u64, kept: u64, who: &str) {
    let found = {
        let rings = RINGS.lock().unwrap_or_else(|e| e.into_inner());
        rings.iter().find_map(|r| {
            r.members[..r.count as usize]
                .iter()
                .position(|&m| m == object.start)
                .map(|m| (r.name, r.ring, m, r.opens[m]))
        })
    };
    let Some((name, ring, member, open)) = found else { return };
    let state = state();
    let chain = title_chain_within::<48>();
    let title = in_title(chain[0]).unwrap_or(false);
    let times = {
        let mut uses = USES.lock().unwrap_or_else(|e| e.into_inner());
        let key = (name, open.map(|o| o.state.flags), state.flags, title);
        let n = uses.get_or_insert_with(HashMap::new).entry(key).or_default();
        *n += 1;
        *n
    };
    if times > SAY {
        return;
    }
    let now = read::<u64>(ring + 0x20);
    let (start, len) = (object.start as u64, object.len as u64);
    tracing::debug!(
        ring = ring_words(name),
        member,
        opened_thread = open.map_or_else(|| "no open seen".to_owned(), |o| flags_words(o.state.flags)),
        opened_live = number(open.and_then(|o| o.state.live)),
        opened_snapshot = number(open.and_then(|o| o.state.snapshot)),
        opened_ring_counter = counter_words(open.map(|o| o.counter)),
        thread = flags_words(state.flags),
        live = number(state.live),
        snapshot = number(state.snapshot),
        ring_counter = counter_words(now),
        address = format_args!("{address:#x}"),
        asked,
        kept,
        who,
        member_base = format_args!("{start:#x}"),
        member_width = len,
        offset = address.wrapping_sub(start),
        past_end = address + asked > start + len,
        asked_by = chain_words(&chain),
        "buffer objects: a list uses a watched ring's member under its open write lock (the first {SAY} of each ring \
         and thread flags at the open and at the use; counted)"
    );
}

pub(crate) fn report() {
    let opens: Vec<String> = {
        let opens = OPENS.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<(&(usize, Option<u8>, bool), &u64)> = opens.iter().flatten().collect();
        rows.sort_by_key(|r| *r.0);
        rows.iter()
            .map(|((name, flags, same), n)| {
                format!(
                    "{} {}{} {n}",
                    ring_words(*name),
                    flags_words(*flags),
                    if *same { " live == snapshot" } else { "" }
                )
            })
            .collect()
    };
    let uses: Vec<String> = {
        let uses = USES.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<(&UseKey, &u64)> = uses.iter().flatten().collect();
        rows.sort_by_key(|r| *r.0);
        rows.iter()
            .map(|((name, opened, used, title), n)| {
                format!(
                    "{} opened {} used {}{} {n}",
                    ring_words(*name),
                    opened.map_or_else(|| "(no open seen)".to_owned(), flags_words),
                    flags_words(*used),
                    if *title { "" } else { " (nearest frame not the title's)" }
                )
            })
            .collect()
    };
    tracing::debug!(
        "  buffer objects, the watched rings since the start: write locks opened by (ring, thread flags, live == \
         snapshot): {}; lists' first uses of a member under its open write lock by (ring, thread flags at the open, at \
         the use, said when the nearest frame at the use is not the title's): {}",
        if opens.is_empty() { "none".to_owned() } else { opens.join(", ") },
        if uses.is_empty() { "none".to_owned() } else { uses.join(", ") },
    );
}
