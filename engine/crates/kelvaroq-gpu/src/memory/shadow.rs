// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod answers;
mod card_register;
mod census;
use census::{Cause, Path as Request};
mod relay;
mod taken_upload;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::{HostList, host};
use crate::memory::heaps::census::{Life, Source};
use crate::memory::watch::PAGE;
use relay::{keep_unstored, land_stretch};

pub(crate) struct Shadow {
    pub(crate) buffer: ID3D12Resource,
    _life: Option<Life>,
    host_shape: std::sync::OnceLock<(u64, windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAGS)>,
    data: *mut u8,
    gpu: u64,
    start: u64,
    len: u64,
    copied: Mutex<Vec<u64>>,
    watched: AtomicU8,
    pending: Mutex<Pending>,
    flights: Mutex<Flights>,
    before: Mutex<Option<Vec<u8>>>,
    used: AtomicU64,
    asked: [AtomicU64; 2],
    unsized_asks: AtomicU64,
    id: u64,
    card: Option<Card>,
    seen: AtomicU64,
    window: bool,
    owned: bool,
    taken: bool,
    pieces: bool,
    fed: bool,
    lines: Option<Lines>,
    uploaded: Option<Arc<crate::memory::buffer_objects::Object>>,
    readback: Option<Arc<crate::memory::copy_back::readbacks::Readback>>,
    held: crate::memory::finals::Held,
    direct: Option<crate::memory::hybrid::direct_reads::Opened>,
    asked_mask: AtomicU64,
    asked_frame: AtomicU64,
    lowered: std::sync::atomic::AtomicBool,
    newest_upload: AtomicU64,
}

struct Lines {
    heap: windows::Win32::Graphics::Direct3D12::ID3D12Heap,
    bytes: u64,
    made: Mutex<Vec<(u64, ID3D12Resource)>>,
}

const BELOW: u64 = 2 << 16;

fn grid_line(offset: u64, element: u64, below: u64) -> Option<u64> {
    const LINE: u64 = 1 << 16;
    if element == 0 {
        return None;
    }
    let at = below.checked_add(offset)?;
    let top = at / LINE;
    (0..element.min(top + 1)).map(|j| (top - j) * LINE).find(|&from| from != below && (at - from).is_multiple_of(element))
}

struct Card {
    _life: Option<Life>,
    hash_life: std::sync::OnceLock<Option<Life>>,
    staging: ID3D12Resource,
    before: Mutex<Option<ID3D12Resource>>,
    dirty: Mutex<Vec<(usize, usize)>>,
    sent: Mutex<Vec<(usize, usize, u64)>>,
    size: u64,
}

pub(crate) static SMALL: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) static MERGE_SETTLES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(super) const CARD_LEAST: u64 = 1 << 20;
const CARD_MOST: u64 = 1024 << 20;

fn card_copy_limit() -> u64 {
    static BYTES: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BYTES.get_or_init(|| {
        std::env::var("KELVAROQ_CARD_BUFFERS_MB").ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .and_then(|mb| mb.checked_mul(1 << 20))
            .unwrap_or(CARD_MOST)
    })
}

static CARD_BYTES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

static CARDED: card_register::Register<Shadow> = card_register::Register::new();

pub(crate) static CARD_STATS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

pub(crate) fn card_stats() -> [u64; 10] {
    let mut out = [0u64; 10];
    for (i, stat) in CARD_STATS.iter().enumerate() {
        out[i] = stat.swap(0, Ordering::Relaxed);
    }
    out[7] = CARDED
        .lock()
        .iter()
        .filter(|w| w.strong_count() > 0)
        .count() as u64;
    out[8] = CARD_BYTES[0].load(Ordering::Relaxed);
    out[9] = CARD_BYTES[1].load(Ordering::Relaxed);
    out
}

pub(crate) fn card_hash_bytes(size: u64) -> u64 {
    (size / PIECE as u64 + 2) * 16
}

fn card_for(size: u64) -> Option<ID3D12Resource> {
    if size < CARD_LEAST || size >= 1 << 30 {
        return None;
    }
    let host = host()?;
    if !host.card_ready() {
        return None;
    }
    if CARD_BYTES[0].fetch_add(size, Ordering::Relaxed) + size > card_copy_limit()
        || !crate::memory::card_budget::may_place(size)
    {
        CARD_BYTES[0].fetch_sub(size, Ordering::Relaxed);
        return None;
    }
    let buffer = host.uav_buffer(crate::memory::host_pools::Pool::Copies, size);
    if buffer.is_none() {
        CARD_BYTES[0].fetch_sub(size, Ordering::Relaxed);
    }
    buffer
}

pub(crate) static RACE: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];

pub(crate) fn race(kind: usize, what: impl FnOnce() -> String) {
    let n = RACE[kind].fetch_add(1, Ordering::Relaxed);
    static SAID: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
    if kind != 6 && SAID[kind].fetch_add(1, Ordering::Relaxed) < 8 {
        tracing::warn!(kind, count = n + 1, "shader-written bytes at risk: {}", what());
    }
}

pub(crate) fn card_dirty(sent_as: u64) -> Vec<(Arc<Shadow>, Vec<(usize, usize)>)> {
    let mut out = Vec::new();
    let mut carded = CARDED.lock();
    let fetched = RELAY_FETCHED.load(Ordering::Acquire);
    carded.retain(|weak| {
        let Some(shadow) = weak.upgrade() else {
            return false;
        };
        let ranges = shadow
            .card
            .as_ref()
            .map(|c| {
                let mut dirty = c.dirty.lock().unwrap_or_else(|e| e.into_inner());
                let ranges = std::mem::take(&mut *dirty);
                let mut sent = c.sent.lock().unwrap_or_else(|e| e.into_inner());
                sent.retain(|s| s.2 > fetched);
                sent.extend(ranges.iter().map(|&(a, b)| (a, b, sent_as)));
                ranges
            })
            .unwrap_or_default();
        if !ranges.is_empty() {
            out.push((shadow, joined(ranges)));
        }
        true
    });
    out
}

pub(crate) fn joined(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (from, to) in ranges {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardSpan {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) first: u32,
    pub(crate) pieces: u32,
    pub(crate) skew: u32,
}

fn card_span_of(start: usize, from: usize, to: usize) -> CardSpan {
    let pieces = pieces_of(start, from, to);
    CardSpan {
        from: from as u32,
        to: to as u32,
        first: pieces.start as u32,
        pieces: pieces.len() as u32,
        skew: (start % PIECE) as u32,
    }
}

fn card_piece_of(start: usize, len: usize, span: &CardSpan, i: u32) -> (usize, usize) {
    let (lo, hi) = piece_at(start, len, (span.first + i) as usize);
    (lo.max(span.from as usize), hi.min(span.to as usize))
}

static PREPARED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn preparing(number: u64) {
    PREPARED.store(number, Ordering::Relaxed);
}

static RELAY_FETCHED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn relay_fetched(number: u64) {
    RELAY_FETCHED.fetch_max(number, Ordering::AcqRel);
}

#[derive(Default)]
struct Pending {
    // Retain insertion order for snapshot reconciliation, while combining
    // exact-range membership and the closed flag in one table.
    list: Vec<(usize, usize)>,
    ranges: std::collections::HashMap<(usize, usize), bool>,
}

impl Pending {
    fn contains(&self, range: &(usize, usize)) -> bool {
        self.ranges.contains_key(range)
    }

    fn push(&mut self, range: (usize, usize)) {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.ranges.entry(range) {
            entry.insert(false);
            self.list.push(range);
        }
    }

    fn mark_closed(&mut self, range: &(usize, usize)) {
        if let Some(closed) = self.ranges.get_mut(range) {
            *closed = true;
        }
    }

    fn mark_open(&mut self, range: &(usize, usize)) {
        if let Some(closed) = self.ranges.get_mut(range) {
            *closed = false;
        }
    }

    fn retain(&mut self, mut keep: impl FnMut(&(usize, usize)) -> bool) {
        let ranges = &mut self.ranges;
        self.list.retain(|range| {
            let kept = keep(range);
            if !kept {
                ranges.remove(range);
            }
            kept
        });
    }

    fn closed(&self, range: &(usize, usize)) -> bool {
        self.ranges.get(range).copied().unwrap_or(false)
    }

    fn iter(&self) -> impl Iterator<Item = &(usize, usize)> {
        self.list.iter()
    }

    fn len(&self) -> usize {
        self.list.len()
    }

    fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

#[cfg(test)]
mod pending_tests {
    use super::Pending;

    #[test]
    fn duplicate_ranges_share_one_entry_and_preserve_closed_state() {
        let mut pending = Pending::default();
        let range = (0x1000, 0x1100);

        assert!(pending.is_empty());
        pending.push(range);
        pending.push(range);
        assert_eq!(pending.len(), 1);
        assert!(pending.contains(&range));
        assert!(!pending.closed(&range));

        pending.mark_closed(&range);
        assert!(pending.closed(&range));
        pending.push(range);
        assert!(pending.closed(&range));

        pending.mark_open(&range);
        assert!(!pending.closed(&range));
    }

    #[test]
    fn retaining_ranges_removes_their_state_together() {
        let mut pending = Pending::default();
        let closed = (0x1000, 0x1100);
        let open = (0x2000, 0x2100);
        pending.push(closed);
        pending.mark_closed(&closed);
        pending.push(open);

        pending.retain(|range| *range != closed);

        assert_eq!(pending.len(), 1);
        assert!(!pending.contains(&closed));
        assert!(!pending.closed(&closed));
        assert!(pending.contains(&open));
        assert!(!pending.closed(&open));
    }

    fn legacy_uncovered_parts(start: usize, end: usize, blocked: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut parts = vec![(start, end)];
        for &(a, e) in blocked {
            let mut rest = Vec::with_capacity(parts.len() + 1);
            for (from, to) in parts {
                if e <= from || a >= to {
                    rest.push((from, to));
                    continue;
                }
                if from < a {
                    rest.push((from, a));
                }
                if e < to {
                    rest.push((e, to));
                }
            }
            parts = rest;
        }
        parts
    }

    #[test]
    fn uncovered_parts_matches_previous_subtraction_for_varied_ranges() {
        for seed in 0..128usize {
            let start = 100 + seed * 7;
            let end = start + 128;
            let blocked: Vec<_> = (0..12)
                .map(|index| {
                    let from = start.saturating_sub(24) + (seed * 17 + index * 29) % 180;
                    let len = 1 + (seed * 11 + index * 7) % 48;
                    (from, from + len)
                })
                .collect();

            assert_eq!(
                super::uncovered_parts(start, end, blocked.clone()),
                legacy_uncovered_parts(start, end, &blocked),
                "mismatch for generated interval set {seed}"
            );
        }
    }

    #[test]
    fn uncovered_parts_handles_unsorted_overlapping_and_nested_snapshots() {
        let parts = super::uncovered_parts(
            0,
            100,
            vec![(70, 90), (20, 50), (35, 80), (10, 15), (120, 140)],
        );
        assert_eq!(parts, vec![(0, 10), (15, 20), (90, 100)]);
    }

    #[test]
    fn uncovered_parts_clips_to_the_shadow_and_handles_full_coverage() {
        assert_eq!(
            super::uncovered_parts(20, 80, vec![(0, 30), (70, 100)]),
            vec![(30, 70)]
        );
        assert!(super::uncovered_parts(20, 80, vec![(0, 80), (30, 100)]).is_empty());
        assert!(super::uncovered_parts(40, 40, vec![(0, 100)]).is_empty());
    }

    #[test]
    fn uncovered_parts_preserves_gaps_between_adjacent_ranges() {
        assert_eq!(
            super::uncovered_parts(0, 64, vec![(8, 16), (24, 32), (40, 48)]),
            vec![(0, 8), (16, 24), (32, 40), (48, 64)]
        );
    }

    #[test]
    fn iteration_visits_every_pending_range_once() {
        let mut pending = Pending::default();
        let ranges = [(0x1000, 0x1100), (0x2000, 0x2200), (0x4000, 0x4400)];
        for range in ranges {
            pending.push(range);
        }
        pending.mark_closed(&ranges[1]);

        let observed: Vec<_> = pending.iter().copied().collect();
        assert_eq!(observed, ranges);
    }
}

/// Return the portions of [start, end) not already covered by pending
/// snapshot intervals. Sorting once avoids rebuilding the remaining-parts
/// vector for every intersecting range.
fn uncovered_parts(start: usize, end: usize, mut blocked: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if start >= end {
        return Vec::new();
    }
    blocked.retain(|&(from, to)| from < end && start < to);
    for range in &mut blocked {
        range.0 = range.0.max(start);
        range.1 = range.1.min(end);
    }
    blocked.retain(|&(from, to)| from < to);
    blocked.sort_unstable();

    let mut parts = Vec::with_capacity(blocked.len().saturating_add(1));
    let mut cursor = start;
    for (from, to) in blocked {
        if to <= cursor {
            continue;
        }
        if from > cursor {
            parts.push((cursor, from));
        }
        cursor = cursor.max(to);
        if cursor >= end {
            break;
        }
    }
    if cursor < end {
        parts.push((cursor, end));
    }
    parts
}

#[derive(Default)]
struct Flights(std::collections::HashMap<(usize, usize), (u32, u64)>);

impl Flights {
    fn declare(&mut self, range: (usize, usize), number: u64) {
        let f = self.0.entry(range).or_insert((0, 0));
        if f.0 == 0 || f.1 != number {
            f.0 += 1;
            f.1 = number;
        }
    }

    fn done(&mut self, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let mut free = Vec::new();
        for range in ranges {
            match self.0.get_mut(range) {
                Some(f) => {
                    f.0 = f.0.saturating_sub(1);
                    if f.0 == 0 {
                        self.0.remove(range);
                        free.push(*range);
                    }
                }
                None => free.push(*range),
            }
        }
        free
    }
}

fn merge_piece(now: &[u8], was: &[u8], title: &mut [u8], at: usize, runs: &mut Vec<(usize, usize)>) {
    for (a, n) in changed_runs(now, was) {
        let (card, title) = (&now[a..a + n], &mut title[a..a + n]);
        if title != card {
            title.copy_from_slice(card);
            runs.push((at + a, n));
        }
    }
}

fn store_runs(
    start: usize,
    bytes: &[u8],
    runs: &[(usize, usize)],
    mut missed: Option<&mut Vec<(usize, usize)>>,
) -> usize {
    let (Some(&(first, _)), Some(&(last, n))) = (runs.first(), runs.last()) else {
        return 0;
    };
    let mut stored = 0;
    crate::memory::watch::our_write(start + first, last + n - first, || {
        for &(a, n) in runs {
            if crate::host::write_mapped((start + a) as *mut u8, bytes[a..a + n].as_ptr(), n) {
                stored += n;
            } else if let Some(missed) = missed.as_deref_mut() {
                missed.push((a, n));
            }
        }
    });
    #[cfg(feature = "diagnostics")]
    for (count, v) in STORED.iter().zip([1, runs.len(), last + n - first, stored]) {
        count.fetch_add(v as u64, Ordering::Relaxed);
    }
    stored
}

#[cfg(feature = "diagnostics")]
static STORED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn outside(from: usize, to: usize, mut skip: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    skip.sort_unstable();
    let mut out = Vec::new();
    let mut at = from;
    for (a, b) in skip {
        if b <= at {
            continue;
        }
        if a >= to {
            break;
        }
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

static POOL: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

fn pooled(n: usize) -> Vec<u8> {
    let fit = {
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        let most = n.saturating_mul(4).max(1 << 20);
        pool.iter()
            .enumerate()
            .filter(|(_, v)| v.capacity() >= n && v.capacity() <= most)
            .min_by_key(|(_, v)| v.capacity())
            .map(|(i, _)| i)
            .map(|i| pool.swap_remove(i))
    };
    let mut v = match fit {
        Some(v) => {
            POOL_COUNTS[0].fetch_add(1, Ordering::Relaxed);
            v
        }
        None => {
            POOL_COUNTS[1].fetch_add(1, Ordering::Relaxed);
            POOL_COUNTS[2].fetch_add(n as u64, Ordering::Relaxed);
            Vec::with_capacity(n)
        }
    };
    v.clear();
    v
}

static POOL_COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn pool_most() -> Option<usize> {
    let caps = crate::memory::commit::caps();
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        crate::memory::commit::say_cap(
            "snapshot pool",
            &match caps {
                Some(c) => format!(
                    "{} MB beside its largest buffer (an eighth of the least of the available memory and the commit margin, \
                     32 to 256 MB)",
                    c.snapshot_pool >> 20
                ),
                None => "512 MB in all with the largest, the fixed bound".to_owned(),
            },
        );
    });
    caps.map(|c| c.snapshot_pool as usize)
}

fn give_back(v: Vec<u8>) {
    let most = pool_most();
    let gone = {
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        pool.push(v);
        pool_keep(&mut pool, most)
    };
    if !gone.is_empty() {
        POOL_COUNTS[3].fetch_add(gone.len() as u64, Ordering::Relaxed);
        POOL_COUNTS[4].fetch_add(gone.iter().map(|v| v.capacity() as u64).sum(), Ordering::Relaxed);
    }
    drop(gone);
}

fn pool_keep(pool: &mut Vec<Vec<u8>>, most: Option<usize>) -> Vec<Vec<u8>> {
    const BEFORE: usize = 512 << 20;
    pool.sort_by_key(|v| std::cmp::Reverse(v.capacity()));
    let mut gone = if pool.len() > 8 { pool.split_off(8) } else { Vec::new() };
    let mut total = 0usize;
    let kept: Vec<Vec<u8>> = std::mem::take(pool)
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let first = i == 0;
            let fits = match most {
                Some(most) => {
                    if !first {
                        total = total.saturating_add(v.capacity());
                    }
                    first || total <= most
                }
                None => {
                    total = total.saturating_add(v.capacity());
                    first || total <= BEFORE
                }
            };
            if fits {
                Some(v)
            } else {
                gone.push(v);
                None
            }
        })
        .collect();
    *pool = kept;
    gone
}

pub(crate) fn pool_line() {
    let (kept, bytes, largest) = {
        let pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        (pool.len(), pool.iter().map(|v| v.capacity() as u64).sum::<u64>(), pool.iter().map(|v| v.capacity()).max().unwrap_or(0))
    };
    let [found, made, made_bytes, let_go, let_go_bytes] = POOL_COUNTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    tracing::info!(
        "snapshot pool: {kept} buffers kept, {} MB, the largest {} MB; since the last line {found} snapshots found a buffer \
         there, {made} made one ({} MB), {let_go} buffers let go by the bound ({} MB); the bound {} \
         (the caps on the commit margin)",
        bytes >> 20,
        largest >> 20,
        made_bytes >> 20,
        let_go_bytes >> 20,
        match pool_most() {
            Some(most) => format!("{} MB beside the largest", most >> 20),
            None => "512 MB in all with the largest, the fixed bound".to_owned(),
        },
    );
}

pub(crate) fn trim_pool() -> u64 {
    let gone = std::mem::take(&mut *POOL.lock().unwrap_or_else(|e| e.into_inner()));
    gone.iter().map(|v| v.capacity() as u64).sum()
}

const NOT_WATCHED: u8 = 2;

const DIFF_CHUNK: usize = 32;

fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let len = a.len().min(b.len());
    let (a_chunks, a_tail) = a[..len].as_chunks::<DIFF_CHUNK>();
    let (b_chunks, b_tail) = b[..len].as_chunks::<DIFF_CHUNK>();
    let (offset, a, b) = match a_chunks.iter().zip(b_chunks).position(|(x, y)| x != y) {
        Some(i) => (i * DIFF_CHUNK, &a_chunks[i][..], &b_chunks[i][..]),
        None => (len - a_tail.len(), a_tail, b_tail),
    };
    a.iter().zip(b).position(|(x, y)| x != y).map(|i| offset + i)
}

fn last_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let len = a.len().min(b.len());
    let (a_chunks, a_tail) = a[..len].as_chunks::<DIFF_CHUNK>();
    let (b_chunks, b_tail) = b[..len].as_chunks::<DIFF_CHUNK>();
    if let Some(i) = a_tail.iter().zip(b_tail).rposition(|(x, y)| x != y) {
        return Some(len - a_tail.len() + i);
    }
    let chunk = a_chunks.iter().zip(b_chunks).rposition(|(x, y)| x != y)?;
    a_chunks[chunk]
        .iter()
        .zip(&b_chunks[chunk])
        .rposition(|(x, y)| x != y)
        .map(|i| chunk * DIFF_CHUNK + i)
}

const PIECE: usize = 64 << 10;

type Job = Box<dyn FnOnce() + Send>;

struct Workers {
    jobs: Mutex<Vec<WideBatch>>,
    more: std::sync::Condvar,
}

struct WideBatch {
    id: u64,
    jobs: std::collections::VecDeque<Job>,
}

thread_local! {
    static WIDE_BEHIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn wide_behind() {
    WIDE_BEHIND.with(|b| b.set(true));
}

static WIDE_POOL: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

#[cfg(feature = "diagnostics")]
pub(crate) fn wide_stats() -> [u64; 7] {
    std::array::from_fn(|i| WIDE_POOL[i].swap(0, Ordering::Relaxed))
}

fn next_job(batches: &mut Vec<WideBatch>) -> Option<Job> {
    let pick = batches.iter().position(|b| !b.jobs.is_empty())?;
    let job = batches[pick].jobs.pop_front();
    batches.retain(|b| !b.jobs.is_empty());
    job
}

fn workers() -> &'static Workers {
    static WORKERS: std::sync::OnceLock<Workers> = std::sync::OnceLock::new();
    static STARTED: std::sync::Once = std::sync::Once::new();
    let workers = WORKERS.get_or_init(|| Workers {
        jobs: Mutex::new(Vec::new()),
        more: std::sync::Condvar::new(),
    });
    STARTED.call_once(|| {
        let n = std::env::var("KELVAROQ_WIDE_THREADS").ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map(|n| n.clamp(1, 64))
            .unwrap_or_else(|| (crate::platform::processors::usable() / 4).clamp(2, 6));
        for i in 0..n {
            let _ = std::thread::Builder::new().name(format!("kelvaroq-wide-{i}")).spawn(move || {
                crate::host::frame_thread();
                let workers = WORKERS.get().expect("made above");
                loop {
                    let job = {
                        let mut jobs = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
                        let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
                        loop {
                            if let Some(job) = next_job(&mut jobs) {
                                break job;
                            }
                            jobs = workers.more.wait(jobs).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let _zone = kelvaroq_tracy::zone!("refresh job");
                    job();
                }
            });
        }
    });
    workers
}

fn wide(jobs: Vec<Job>) {
    let _zone = kelvaroq_tracy::zone!("refreshes spread over threads");
    if jobs.len() < 2 {
        for job in jobs {
            job();
        }
        return;
    }
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let id = CALLS.fetch_add(1, Ordering::Relaxed);
    let behind = WIDE_BEHIND.with(|b| b.get());
    let started = std::time::Instant::now();
    let workers = workers();
    let left = Arc::new((Mutex::new(jobs.len()), std::sync::Condvar::new()));
    {
        let mut queue = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let jobs = jobs
            .into_iter()
            .map(|job| {
                let left = left.clone();
                Box::new(move || {
                    job();
                    let mut n = left.0.lock().unwrap_or_else(|e| e.into_inner());
                    *n -= 1;
                    if *n == 0 {
                        left.1.notify_all();
                    }
                }) as Job
            })
            .collect();
        queue.push(WideBatch { id, jobs });
    }
    workers.more.notify_all();
    loop {
        let job = {
            let mut queue = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
            let foreign = queue.iter().position(|b| !b.jobs.is_empty()).is_some_and(|i| queue[i].id != id);
            let job = next_job(&mut queue);
            if foreign && job.is_some() {
                WIDE_POOL[6].fetch_add(1, Ordering::Relaxed);
            }
            job
        };
        match job {
            Some(job) => {
                let _zone = kelvaroq_tracy::zone!("refresh job");
                job()
            }
            None => break,
        }
    }
    let ran = started.elapsed();
    let mut n = left.0.lock().unwrap_or_else(|e| e.into_inner());
    let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::WideWait, *n as u64);
    while *n > 0 {
        n = left.1.wait(n).unwrap_or_else(|e| e.into_inner());
    }
    drop(n);
    let at = if behind { 3 } else { 0 };
    WIDE_POOL[at].fetch_add(1, Ordering::Relaxed);
    WIDE_POOL[at + 1].fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
    WIDE_POOL[at + 2].fetch_add(started.elapsed().saturating_sub(ran).as_micros() as u64, Ordering::Relaxed);
}

pub(crate) fn wide_run(jobs: Vec<Box<dyn FnOnce() + Send>>) {
    wide(jobs);
}

pub(crate) fn wide_scoped(jobs: Vec<Box<dyn FnOnce() + Send + '_>>) {
    let panicked: Mutex<Option<Box<dyn std::any::Any + Send>>> = Mutex::new(None);
    let caught: Vec<Box<dyn FnOnce() + Send + '_>> = jobs
        .into_iter()
        .map(|job| {
            let panicked = &panicked;
            Box::new(move || {
                if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
                    panicked.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(p);
                }
            }) as Box<dyn FnOnce() + Send + '_>
        })
        .collect();
    let lent: Vec<Job> = caught.into_iter().map(|job| unsafe { lend(job) }).collect();
    wide(lent);
    if let Some(p) = panicked.into_inner().unwrap_or_else(|e| e.into_inner()) {
        std::panic::resume_unwind(p);
    }
}

unsafe fn lend<'a>(job: Box<dyn FnOnce() + Send + 'a>) -> Job {
    unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'a>, Job>(job) }
}

const WIDE_JOB: usize = 1 << 20;

static SNAPS: Mutex<Vec<(usize, usize, usize)>> = Mutex::new(Vec::new());

pub(crate) fn take_snapshots() {
    let _zone = kelvaroq_tracy::zone!("snapshots of ranges shaders may write");
    let snaps = std::mem::take(&mut *SNAPS.lock().unwrap_or_else(|e| e.into_inner()));
    if snaps.is_empty() {
        return;
    }
    RACE[6].fetch_add(snaps.len() as u64, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    let _timed = Timed(std::time::Instant::now(), 9);
    #[cfg(feature = "diagnostics")]
    SNAP_STATS[8].fetch_add(1, Ordering::Relaxed);
    wide(copy_jobs(snaps));
}

#[cfg(feature = "diagnostics")]
static GAPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
pub(crate) fn gaps_stats() -> [u64; 2] {
    std::array::from_fn(|i| GAPS[i].swap(0, Ordering::Relaxed))
}

#[cfg(feature = "diagnostics")]
static SNAP_STATS: [AtomicU64; 13] = [const { AtomicU64::new(0) }; 13];

#[cfg(feature = "diagnostics")]
pub(crate) fn snap_stats() -> [u64; 13] {
    std::array::from_fn(|i| SNAP_STATS[i].swap(0, Ordering::Relaxed))
}

#[cfg(feature = "diagnostics")]
struct Timed(std::time::Instant, usize);

#[cfg(feature = "diagnostics")]
impl Drop for Timed {
    fn drop(&mut self) {
        SNAP_STATS[self.1].fetch_add(self.0.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}

fn locked<T>(m: &Mutex<T>, slot: usize) -> std::sync::MutexGuard<'_, T> {
    match m.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            #[cfg(feature = "diagnostics")]
            let waiting = std::time::Instant::now();
            let g = m.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(feature = "diagnostics")]
            SNAP_STATS[slot].fetch_add(waiting.elapsed().as_micros() as u64, Ordering::Relaxed);
            #[cfg(not(feature = "diagnostics"))]
            let _ = slot;
            g
        }
    }
}

fn copy_jobs(copies: Vec<(usize, usize, usize)>) -> Vec<Job> {
    let mut jobs: Vec<Job> = Vec::new();
    let mut group: Vec<(usize, usize, usize)> = Vec::new();
    let mut bytes = 0;
    let flush = |group: &mut Vec<(usize, usize, usize)>, jobs: &mut Vec<Job>| {
        let group = std::mem::take(group);
        if !group.is_empty() {
            jobs.push(Box::new(move || {
                for (src, dst, len) in group {
                    unsafe { std::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, len) };
                }
            }));
        }
    };
    for (src, dst, len) in copies {
        let mut at = 0;
        while at < len {
            let n = (WIDE_JOB - bytes).min(len - at);
            group.push((src + at, dst + at, n));
            at += n;
            bytes += n;
            if bytes >= WIDE_JOB {
                flush(&mut group, &mut jobs);
                bytes = 0;
            }
        }
    }
    flush(&mut group, &mut jobs);
    jobs
}

pub(crate) fn find_all(work: &[(Arc<Shadow>, usize, usize)]) -> Vec<Vec<(usize, usize)>> {
    let _zone = kelvaroq_tracy::zone!("what shaders wrote: find changed pieces");
    let scans = work
        .iter()
        .map(|(shadow, address, end)| {
            let (from, to) = shadow.inside(*address, end.saturating_sub(*address));
            if shadow.direct.is_some() {
                return (0, 0, 0, 0, 0);
            }
            match shadow.before.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                Some(before) => (shadow.data as usize, before.as_ptr() as usize, shadow.start as usize, from, to),
                None => {
                    if from < to {
                        let id = shadow.id;
                        race(4, || format!("copy {id}: compare of {address:#x}..{end:#x} found no snapshot"));
                    }
                    (0, 0, 0, 0, 0)
                }
            }
        })
        .collect();
    find_pieces(scans)
}

fn find_pieces(scans: Vec<(usize, usize, usize, usize, usize)>) -> Vec<Vec<(usize, usize)>> {
    type Found = Vec<(usize, usize, Vec<(usize, usize)>)>;
    type Part = (usize, usize, usize, usize, usize, usize, usize);
    let found: Arc<Mutex<Found>> = Arc::default();
    let mut jobs: Vec<Job> = Vec::new();
    let mut group: Vec<Part> = Vec::new();
    let mut bytes = 0;
    let flush = |group: &mut Vec<Part>, jobs: &mut Vec<Job>| {
        let group = std::mem::take(group);
        if group.is_empty() {
            return;
        }
        let found = found.clone();
        jobs.push(Box::new(move || {
            let mut mine: Found = Vec::with_capacity(group.len());
            for (data, before, start, from, to, which, place) in group {
                let mut pieces = Vec::new();
                let mut at = from;
                while at < to {
                    let n = (PIECE - (start + at) % PIECE).min(to - at);
                    let (now, old) = unsafe {
                        (
                            std::slice::from_raw_parts((data + at) as *const u8, n),
                            std::slice::from_raw_parts((before + at) as *const u8, n),
                        )
                    };
                    if now != old {
                        pieces.push((at, n));
                    }
                    at += n;
                }
                mine.push((which, place, pieces));
            }
            found.lock().unwrap_or_else(|e| e.into_inner()).extend(mine);
        }));
    };
    let count = scans.len();
    for (which, (data, before, start, from, to)) in scans.into_iter().enumerate() {
        let (mut at, mut place) = (from, 0);
        while at < to {
            let room = (WIDE_JOB - bytes).max(PIECE);
            let mut next = (at + room).min(to);
            if next < to {
                next -= (start + next) % PIECE;
                if next <= at {
                    next = (at + PIECE - (start + at) % PIECE).min(to);
                }
            }
            group.push((data, before, start, at, next, which, place));
            bytes += next - at;
            place += 1;
            at = next;
            if bytes >= WIDE_JOB {
                flush(&mut group, &mut jobs);
                bytes = 0;
            }
        }
    }
    flush(&mut group, &mut jobs);
    wide(jobs);
    let mut found = std::mem::take(&mut *found.lock().unwrap_or_else(|e| e.into_inner()));
    found.sort_unstable_by_key(|f| (f.0, f.1));
    let mut out = vec![Vec::new(); count];
    for (which, _, pieces) in found {
        out[which].extend(pieces);
    }
    out
}

static BACK_CLASS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

pub(crate) fn back_line(frames: f64) {
    #[cfg(feature = "diagnostics")]
    {
        let s = STORED.each_ref().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames);
        if s[0] > 0.0 {
            tracing::debug!(
                "what the card changed, stored into title memory per frame: {:.1} stores of {:.1} runs, {:.1} KB stored \
                 of {:.1} KB from each store's first run to its last",
                s[0],
                s[1],
                s[3] / 1024.0,
                s[2] / 1024.0,
            );
        }
    }
    let c: Vec<f64> = BACK_CLASS.iter().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    if c.iter().all(|&v| v == 0.0) {
        return;
    }
    let mb = |v: f64| v / (1 << 20) as f64;
    tracing::debug!(
        "shader writes looked for on the CPU per frame: {:.1} MB compared in {:.0} ranges of windows outside buffers ({:.1} MB \
         snapshotted), {:.1} MB in {:.0} ranges of title buffers' copies ({:.1} MB snapshotted), of them {:.1} MB in copies \
         of 1 MiB or more (the card would look there)",
        mb(c[2]),
        c[5],
        mb(c[0]),
        mb(c[3]),
        c[6],
        mb(c[1]),
        mb(c[4]),
    );
}

fn back_piece(
    host: &mut [u8],
    old: &[u8],
    title: &mut Vec<u8>,
    runs: &mut Vec<(usize, usize)>,
    read: impl FnOnce(usize, &mut [u8]) -> bool,
) -> Option<usize> {
    let first = first_difference(host, old)?;
    let last = last_difference(host, old).unwrap_or(first);
    let n = last + 1 - first;
    let (host, old) = (&mut host[first..=last], &old[first..=last]);
    title.clear();
    title.resize(n, 0);
    if !read(first, title) {
        return None;
    }
    runs.clear();
    merge_piece(host, old, title, 0, runs);
    host.copy_from_slice(title);
    (!runs.is_empty()).then_some(first)
}

static MERGED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn merged_stats() -> [u64; 3] {
    [0, 1, 2].map(|i| MERGED[i].swap(0, Ordering::Relaxed))
}

fn changed_runs(now: &[u8], was: &[u8]) -> Vec<(usize, usize)> {
    let n = now.len().min(was.len());
    let mut runs = Vec::new();
    let mut i = 0;
    while i < n {
        while i + 8 <= n && now[i..i + 8] == was[i..i + 8] {
            i += 8;
        }
        while i < n && now[i] == was[i] {
            i += 1;
        }
        if i >= n {
            break;
        }
        let first = i;
        while i < n && now[i] != was[i] {
            i += 1;
        }
        runs.push((first, i - first));
    }
    runs
}

pub(crate) static LIVE: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

static OWNED_LIVE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn owned_copies() -> [u64; 3] {
    std::array::from_fn(|i| OWNED_LIVE[i].load(Ordering::Relaxed))
}

#[cfg(feature = "diagnostics")]
pub(crate) fn owned_in(from: u64, to: u64) -> Vec<(u64, u64, bool)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut add = |s: &Arc<Shadow>| {
        if s.owned && !s.taken && !s.fed && !s.pieces && s.uploaded.is_none() && s.direct.is_none() && seen.insert(Arc::as_ptr(s) as usize) {
            out.push((s.start, s.len, s.window));
        }
    };
    for entry in buffers().range((from, 0)..(to, 0)) {
        if let Some(s) = &entry.1.shadow {
            add(s);
        }
    }
    for s in LOOSE.lock().unwrap_or_else(|e| e.into_inner()).range((from, 0)..(to, 0)) {
        add(s.1);
    }
    out
}

static TAKEN_LIVE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn taken_copies() -> [u64; 2] {
    std::array::from_fn(|i| TAKEN_LIVE[i].load(Ordering::Relaxed))
}

static UPLOADED_LIVE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn uploaded_copies() -> [u64; 2] {
    std::array::from_fn(|i| UPLOADED_LIVE[i].load(Ordering::Relaxed))
}

impl Drop for Shadow {
    fn drop(&mut self) {
        super::census_paths::dropped(self);
        if self.pieces {
            return;
        }
        LIVE[0].fetch_sub(1, Ordering::Relaxed);
        LIVE[1].fetch_sub(self.len, Ordering::Relaxed);
        let window = self.window;
        if self.direct.is_some() {
            crate::memory::hybrid::direct_reads::closed(self.len);
        } else if self.uploaded.is_some() {
            UPLOADED_LIVE[0].fetch_sub(1, Ordering::Relaxed);
            UPLOADED_LIVE[1].fetch_sub(self.len.next_multiple_of(1 << 16), Ordering::Relaxed);
        } else if self.fed {
        } else if self.owned {
            OWNED_LIVE[0].fetch_sub(1, Ordering::Relaxed);
            OWNED_LIVE[1].fetch_sub(self.len.next_multiple_of(1 << 16), Ordering::Relaxed);
            if window {
                OWNED_LIVE[2].fetch_sub(1, Ordering::Relaxed);
            }
            if self.taken {
                TAKEN_LIVE[0].fetch_sub(1, Ordering::Relaxed);
                TAKEN_LIVE[1].fetch_sub(self.len.next_multiple_of(1 << 16), Ordering::Relaxed);
            }
        } else if self.card.is_none() && !window && self.len.next_multiple_of(1 << 16) < CARD_LEAST {
            SMALL[0].fetch_sub(1, Ordering::Relaxed);
        }
        if let Some(card) = &mut self.card {
            CARD_BYTES[0].fetch_sub(card.size, Ordering::Relaxed);
            if card.before.get_mut().unwrap_or_else(|e| e.into_inner()).is_some() {
                CARD_BYTES[1].fetch_sub(card_hash_bytes(card.size), Ordering::Relaxed);
            }
        }
    }
}

fn pieces_of(start: usize, from: usize, to: usize) -> std::ops::Range<usize> {
    let first = start / PIECE;
    (start + from) / PIECE - first..(start + to - 1) / PIECE - first + 1
}

fn piece_at(start: usize, len: usize, piece: usize) -> (usize, usize) {
    let first = start / PIECE;
    let lo = ((first + piece) * PIECE).saturating_sub(start);
    let hi = ((first + piece + 1) * PIECE - start).min(len);
    (lo, hi)
}

static LET_GO: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
pub(crate) fn windows() -> [u64; 3] {
    let asked: u64 = {
        let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
        loose
            .values()
            .map(|s| {
                let low = s.asked[0].load(Ordering::Relaxed);
                let high = s.asked[1].load(Ordering::Relaxed);
                high.saturating_sub(low)
            })
            .sum()
    };
    [LET_GO[0].load(Ordering::Relaxed), LET_GO[1].load(Ordering::Relaxed), asked]
}

#[cfg(feature = "diagnostics")]
pub(crate) fn window_use() -> [u64; 7] {
    let mut out = [0u64; 7];
    let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
    for s in loose.values() {
        let copied = s.copied.lock().unwrap_or_else(|e| e.into_inner());
        let pages = copied.iter().filter(|&&at| at != 0).count() as u64;
        out[0] += (pages * PAGE as u64).min(s.len);
        if crate::host::references(&s.buffer) > 1 {
            out[1] += 1;
            out[2] += s.len;
        }
        if Arc::strong_count(s) > 1 {
            out[3] += 1;
            out[4] += s.len;
        }
        if s.unsized_asks.load(Ordering::Relaxed) > 0 {
            out[5] += 1;
            out[6] += s.len;
        }
    }
    out
}

pub(crate) fn let_go_idle() {
    census::report();
    const IDLE_FRAMES: u64 = 4;
    let gone: Vec<Arc<Shadow>> = {
        let mut map = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
        if map.is_empty() {
            return;
        }
        let idle_ms = crate::host::ram_idle_ms(crate::host::available_physical_ram());
        let idle: Vec<(u64, u64)> = map
            .iter()
            .filter(|(_, s)| {
                !s.owned
                    && Arc::strong_count(s) == 1
                    && crate::host::long_ago(s.used.load(Ordering::Relaxed), idle_ms, IDLE_FRAMES)
                    && crate::host::references(&s.buffer) == 1
            })
            .map(|(key, _)| *key)
            .collect();
        idle.into_iter().filter_map(|key| map.remove(&key)).collect()
    };
    if !gone.is_empty() {
        let (went, bytes) = (gone.len(), gone.iter().map(|s| s.len).sum::<u64>());
        crate::host::trail(|| {
            format!("sweep: {went} host copies of windows of title memory let go ({} KiB), held by no list and no slot", bytes >> 10)
        });
    }
    for shadow in gone {
        LET_GO[0].fetch_add(1, Ordering::Relaxed);
        LET_GO[1].fetch_add(shadow.len, Ordering::Relaxed);
        crate::host::retire(shadow);
    }
}

pub(crate) fn census() -> [u64; 16] {
    let mut out = [0u64; 16];
    out[0] = LIVE[0].load(Ordering::Relaxed);
    out[1] = LIVE[1].load(Ordering::Relaxed);
    {
        let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen = std::collections::HashSet::new();
        for s in loose.values().filter(|s| seen.insert(Arc::as_ptr(s) as usize)) {
            out[2] += 1;
            out[3] += s.len;
            out[4] += s.asked[1].load(Ordering::Relaxed).saturating_sub(s.asked[0].load(Ordering::Relaxed)).min(s.len);
            let pages = s.copied.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|&&at| at != 0).count() as u64;
            out[5] += (pages * PAGE as u64).min(s.len);
            if s.unsized_asks.load(Ordering::Relaxed) > 0 {
                out[6] += s.len;
            }
            if crate::host::references(&s.buffer) > 1 {
                out[7] += s.len;
            }
        }
    }
    out[8] = LET_GO[0].load(Ordering::Relaxed);
    out[9] = LET_GO[1].load(Ordering::Relaxed);
    {
        let pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        out[14] = pool.len() as u64;
        out[15] = pool.iter().map(|v| v.capacity() as u64).sum();
    }
    let carded: Vec<Arc<Shadow>> = CARDED
        .lock()
        .iter()
        .filter_map(std::sync::Weak::upgrade)
        .collect();
    for s in carded {
        if let Some(card) = &s.card {
            out[10] += 1;
            out[11] += card.size;
            if card.before.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                out[12] += 1;
                out[13] += card.size;
            }
        }
        if Arc::strong_count(&s) == 1 {
            crate::host::retire(s);
        }
    }
    out
}

pub(crate) fn windows_fill() -> Vec<(u64, u64, u64)> {
    let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = std::collections::HashSet::new();
    loose
        .values()
        .filter(|s| seen.insert(Arc::as_ptr(s) as usize))
        .map(|s| {
            let (copied, pages) = s.pages_copied(0, s.len);
            (s.len, copied, pages)
        })
        .collect()
}

unsafe impl Send for Shadow {}
unsafe impl Sync for Shadow {}

impl Shadow {
    pub(crate) fn pages_copied(&self, at: u64, len: u64) -> (u64, u64) {
        let page = PAGE as u64;
        let base = self.start / page;
        let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let end = ((self.start + at + len).div_ceil(page) - base).min(copied.len() as u64) as usize;
        let first = (((self.start + at) / page).saturating_sub(base) as usize).min(end);
        (copied[first..end].iter().filter(|&&c| c != 0).count() as u64, (end - first) as u64)
    }

    pub(crate) fn gpu(&self, address: u64) -> u64 {
        self.gpu + (address - self.start)
    }

    pub(crate) fn span(&self) -> (u64, u64) {
        (self.start, self.len)
    }

    pub(crate) fn offset_in(&self, address: u64) -> Option<u64> {
        address.checked_sub(self.start).filter(|&at| at < self.len)
    }

    pub(crate) fn left(&self, address: u64) -> u64 {
        (self.start + self.len).saturating_sub(address)
    }

    pub(crate) fn room(&self, address: u64) -> u64 {
        let width = if self.owned { self.len.next_multiple_of(1 << 16) } else { self.len };
        (self.start + width).saturating_sub(address)
    }

    pub(crate) fn unwatched(&self) -> bool {
        self.watched.load(Ordering::Relaxed) == NOT_WATCHED
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn used_again(&self) {
        if self.window {
            crate::host::note_used(&self.used);
        }
        self.note_card_use();
    }

    fn note_card_use(&self) {
        if self.card.is_none() {
            return;
        }
        crate::host::note_used(&self.used);
        if self.lowered.load(Ordering::Relaxed) && self.lowered.swap(false, Ordering::Relaxed) {
            crate::memory::host_pools::cold_priority(&self.buffer, true);
        }
    }

    pub(crate) fn used_by(self: &Arc<Self>, list: &HostList, address: u64, len: u64, ask: crate::diag::refresh_asks::Ask) {
        self.used_again();
        self.note_asked();
        if let Some(object) = &self.uploaded
            && object.lock_open()
            && list.note_open_use(object)
        {
            #[cfg(feature = "diagnostics")]
            crate::memory::buffer_objects::rings::used(object, address, len, len.min(self.start + self.len - address), ask.who_words());
        }
        #[cfg(not(feature = "diagnostics"))]
        let _ = (address, len, ask);
    }

    pub(crate) fn window(&self) -> bool {
        self.window
    }

    pub(crate) fn offset(&self, address: u64) -> u64 {
        address - self.start
    }

    pub(crate) fn refresh(self: &Arc<Self>, list: &HostList, address: u64, len: u64, ask: crate::diag::refresh_asks::Ask) {
        let _zone = kelvaroq_tracy::zone_fine!("mirror: refresh asked");
        if self.owned {
            self.owned_use(list, address, len, ask);
            return;
        }
        self.note_card_use();
        let len = len.min(self.start + self.len - address);
        list.defer_refresh(self, address as usize, len as usize, ask);
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn refresh_asked(self: &Arc<Self>, list: &HostList, address: u64, len: u64) -> bool {
        if self.owned {
            return list.holds_copy(self);
        }
        let len = len.min(self.start + self.len - address);
        list.refresh_asked(self, address as usize, len as usize)
    }

    pub(crate) fn only_held(&self) -> bool {
        self.owned
    }

    fn note_asked(&self) {
        if self.uploaded.is_none() || !crate::memory::hybrid::direct_reads::on() {
            return;
        }
        let frame = crate::submission::frame::current();
        let last = self.asked_frame.swap(frame, Ordering::Relaxed);
        let age = frame.saturating_sub(last);
        let mask = self.asked_mask.load(Ordering::Relaxed);
        let mask = if age >= 64 { 0 } else { mask << age };
        self.asked_mask.store(mask | 1, Ordering::Relaxed);
    }

    fn asked_lately(&self, frame: u64) -> (u32, u64) {
        let age = frame.saturating_sub(self.asked_frame.load(Ordering::Relaxed));
        let mask = self.asked_mask.load(Ordering::Relaxed);
        (if age >= 64 { 0 } else { (mask << age).count_ones() }, age)
    }

    pub(crate) fn owned_use(self: &Arc<Self>, list: &HostList, address: u64, asked: u64, ask: crate::diag::refresh_asks::Ask) -> bool {
        let len = asked.min(self.start + self.len - address);
        let first = list.hold_copy(self);
        if let Some(object) = &self.uploaded {
            self.note_asked();
            if object.lock_open() && list.note_open_use(object) {
                #[cfg(feature = "diagnostics")]
                crate::memory::buffer_objects::rings::used(object, address, asked, len, ask.who_words());
            }
            #[cfg(not(feature = "diagnostics"))]
            let _ = (address, len, asked, ask);
            return first;
        }
        if self.fed {
            return first;
        }
        #[cfg(feature = "diagnostics")]
        crate::memory::regions::kept(address as usize, len as usize);
        #[cfg(not(feature = "diagnostics"))]
        let _ = (address, len);
        first
    }

    pub(crate) fn refresh_exact(self: &Arc<Self>, list: &HostList, address: u64, len: u64, ask: crate::diag::refresh_asks::Ask) {
        let _zone = kelvaroq_tracy::zone_fine!("mirror: exact refresh asked");
        if self.owned {
            self.owned_use(list, address, len, ask);
            return;
        }
        self.note_card_use();
        let len = len.min(self.start + self.len - address);
        list.defer_exact(self, address as usize, len as usize, ask);
    }

    pub(crate) fn host_shape(&self) -> (u64, windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_FLAGS) {
        *self.host_shape.get_or_init(|| {
            let d = unsafe { self.buffer.GetDesc() };
            (d.Width, d.Flags)
        })
    }

    fn new(buffer: ID3D12Resource, data: *mut u8, gpu: u64, start: u64, len: u64) -> Shadow {
        let pages = (start + len).div_ceil(PAGE as u64) - start / PAGE as u64;
        LIVE[0].fetch_add(1, Ordering::Relaxed);
        LIVE[1].fetch_add(len, Ordering::Relaxed);
        Shadow {
            buffer,
            _life: None,
            host_shape: std::sync::OnceLock::new(),
            data,
            gpu,
            start,
            len,
            copied: Mutex::new(vec![0; pages as usize]),
            watched: AtomicU8::new(0),
            pending: Mutex::default(),
            flights: Mutex::default(),
            before: Mutex::default(),
            used: AtomicU64::new(crate::host::moment()),
            asked: [AtomicU64::new(u64::MAX), AtomicU64::new(0)],
            unsized_asks: AtomicU64::new(0),
            id: {
                static NEXT: AtomicU64 = AtomicU64::new(1);
                NEXT.fetch_add(1, Ordering::Relaxed)
            },
            card: None,
            seen: AtomicU64::new(u64::MAX),
            window: false,
            owned: false,
            taken: false,
            pieces: false,
            fed: false,
            lines: None,
            uploaded: None,
            readback: None,
            held: Default::default(),
            direct: None,
            asked_mask: AtomicU64::new(0),
            asked_frame: AtomicU64::new(crate::submission::frame::current()),
            lowered: std::sync::atomic::AtomicBool::new(false),
            newest_upload: AtomicU64::new(0),
        }
    }

    pub(crate) fn pieces(buffer: ID3D12Resource, start: u64, len: u64) -> Shadow {
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, 0);
        LIVE[0].fetch_sub(1, Ordering::Relaxed);
        shadow.len = len;
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.pieces = true;
        shadow
    }

    pub(crate) fn pieces_buffer(&self) -> bool {
        self.pieces
    }

    fn owned_copy(start: u64, len: u64, window: bool) -> Option<Shadow> {
        let size = len.next_multiple_of(1 << 16);
        let pooled = if window { None } else { crate::memory::alias_pool::buffer(start as usize, size) }.and_then(|(heap, offset)| {
            let buffer = host()?.uav_buffer_from(&heap, offset, size).filter(|buffer| crate::memory::alias_pool::hold(buffer, &heap));
            if buffer.is_none() {
                crate::memory::alias_pool::refused();
            }
            buffer
        });
        let dedicated = pooled.is_none();
        let buffer = match pooled {
            Some(buffer) => buffer,
            None => host()?.uav_buffer(crate::memory::host_pools::Pool::Copies, size)?,
        };
        crate::host::name(&buffer, || format!("title memory {start:#x}+{len:#x}, the GPU's"));
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, len);
        if dedicated {
            shadow._life = Life::begin(Source::Owned, size);
        }
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.window = window;
        shadow.owned = true;
        shadow.taken = !window && crate::memory::regions::in_taken(start as usize, len as usize);
        OWNED_LIVE[0].fetch_add(1, Ordering::Relaxed);
        OWNED_LIVE[1].fetch_add(size, Ordering::Relaxed);
        if window {
            OWNED_LIVE[2].fetch_add(1, Ordering::Relaxed);
        }
        if shadow.taken {
            TAKEN_LIVE[0].fetch_add(1, Ordering::Relaxed);
            TAKEN_LIVE[1].fetch_add(size, Ordering::Relaxed);
            shadow.readback = crate::memory::copy_back::readbacks::of(start as usize, len as usize);
        }
        tracing::trace!(
            start = format_args!("{start:#x}"),
            len,
            window,
            "host copy: of memory the GPU owns, made in the card's memory"
        );
        Some(shadow)
    }

    pub(crate) fn owned(&self) -> bool {
        self.owned && self.uploaded.is_none() && !self.fed && self.direct.is_none()
    }

    fn fed_copy(start: u64, len: u64) -> Option<Shadow> {
        let size = len.next_multiple_of(1 << 16);
        let (buffer, heap) = host()?.uav_buffer_in_heap(crate::memory::host_pools::Pool::FedHeap, size, BELOW)?;
        crate::host::name(&buffer, || format!("the title's graphics heap {start:#x}+{len:#x}, fed in the card's memory"));
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, len);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.fed = true;
        shadow.lines = Some(Lines { heap, bytes: size, made: Mutex::new(Vec::new()) });
        Some(shadow)
    }

    pub(crate) fn has_grids(&self) -> bool {
        self.lines.is_some()
    }

    pub(crate) fn on_element(&self, address: u64, element: u64) -> Option<(ID3D12Resource, u64, u64)> {
        let lines = self.lines.as_ref()?;
        let offset = address.checked_sub(self.start)?;
        let from = grid_line(offset, element, BELOW)?;
        let end = BELOW + lines.bytes;
        if from >= end {
            return None;
        }
        let bytes = end - from;
        let at = BELOW + offset - from;
        let mut made = lines.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(buffer) = made.iter().find(|m| m.0 == from) {
            return Some((buffer.1.clone(), at, bytes));
        }
        let buffer = host()?.uav_buffer_from(&lines.heap, from, bytes)?;
        crate::host::name(&buffer, || {
            format!("the title's graphics heap fed in the card's memory from {from:#x}, for typed views on an element")
        });
        tracing::debug!(
            "fed graphics heap: a buffer of {} MB placed at {from:#x} of its host heap of {} MB for typed buffer views of \
             {element}-byte elements on its element grid",
            bytes >> 20,
            end >> 20
        );
        made.push((from, buffer.clone()));
        Some((buffer, at, bytes))
    }

    pub(crate) fn fed(&self) -> bool {
        self.fed
    }

    pub(crate) fn writes_stay(&self) -> bool {
        self.fed
    }

    pub(crate) fn readback(&self) -> Option<&Arc<crate::memory::copy_back::readbacks::Readback>> {
        self.readback.as_ref()
    }

    pub(crate) fn uploaded(&self) -> bool {
        self.uploaded.is_some()
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn object(&self) -> Option<&Arc<crate::memory::buffer_objects::Object>> {
        self.uploaded.as_ref()
    }

    fn uploaded_copy(object: Arc<crate::memory::buffer_objects::Object>) -> Option<Shadow> {
        if let Some(shadow) = Shadow::direct_object(&object) {
            return Some(shadow);
        }
        let (start, len) = (object.start as u64, object.len as u64);
        let size = len.next_multiple_of(1 << 16);
        let buffer = host()?.uav_buffer(crate::memory::host_pools::Pool::Copies, size)?;
        crate::host::name(&buffer, || format!("buffer object {start:#x}+{len:#x}, uploaded"));
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, start, len);
        shadow._life = Life::begin(Source::Uploaded, size);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.uploaded = Some(object);
        UPLOADED_LIVE[0].fetch_add(1, Ordering::Relaxed);
        UPLOADED_LIVE[1].fetch_add(size, Ordering::Relaxed);
        Some(shadow)
    }

    fn direct_object(object: &Arc<crate::memory::buffer_objects::Object>) -> Option<Shadow> {
        let (start, len) = (object.start as u64, object.len as u64);
        let base = start & !((64 << 10) - 1);
        let bytes = (start + len).next_multiple_of(64 << 10) - base;
        let demoted = DEMOTED.lock().unwrap_or_else(|e| e.into_inner()).contains(&start);
        if !crate::memory::hybrid::direct_reads::wanted(bytes, demoted) {
            return None;
        }
        let opened = crate::memory::hybrid::direct_reads::open(base, bytes, (start, len))?;
        let buffer = opened.buffer.clone();
        crate::host::name(&buffer, || format!("buffer object {start:#x}+{len:#x}, in place"));
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let mut shadow = Shadow::new(buffer, std::ptr::null_mut(), gpu, base, bytes);
        *shadow.watched.get_mut() = NOT_WATCHED;
        shadow.owned = true;
        shadow.uploaded = Some(object.clone());
        shadow.direct = Some(opened);
        Some(shadow)
    }

    fn inside(&self, address: usize, len: usize) -> (usize, usize) {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let from = address.clamp(start, end);
        (from - start, (address + len).clamp(from, end) - start)
    }

    #[track_caller]
    pub(crate) fn gpu_writes(self: &Arc<Self>, list: &HostList, address: u64, len: u64) {
        let _zone = kelvaroq_tracy::zone_fine!("mirror: shader writes declared");
        if self.fed {
            list.hold_copy(self);
            return;
        }
        let len = len.min(self.left(address));
        if let Some(object) = &self.uploaded {
            object.leave(crate::memory::buffer_objects::Leave::ShaderWrites);
            if self.direct.is_some() {
                list.defer_gpu_write(self, address as usize, len as usize);
                return;
            }
            list.hold_copy(self);
            return;
        }
        if self.owned {
            if self.pieces {
                crate::memory::streamed::card_pieces::gpu_written(address, len);
            }
            list.hold_copy(self);
            if self.readback.is_some() {
                list.note_readback(self, address as usize, len as usize);
            }
            #[cfg(feature = "diagnostics")]
            crate::memory::regions::unbacked(address as usize, len as usize);
            return;
        }
        list.defer_gpu_write(self, address as usize, len as usize);
    }

    pub(crate) fn closing(&self, address: usize, len: usize) {
        if self.owned {
            return;
        }
        let range = (address, address + len);
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        self.flights.lock().unwrap_or_else(|e| e.into_inner()).declare(range, PREPARED.load(Ordering::Relaxed));
        if pending.contains(&range) {
            return;
        }
        pending.push(range);
        pending.mark_closed(&range);
    }

    pub(crate) fn writing(&self, address: usize, len: usize) {
        if self.owned {
            return;
        }
        let range = (address, address + len);
        let mut pending = locked(&self.pending, 2);
        #[cfg(feature = "diagnostics")]
        {
            SNAP_STATS[0].fetch_add(1, Ordering::Relaxed);
            SNAP_STATS[1].fetch_add(pending.len() as u64, Ordering::Relaxed);
        }
        {
            let mut flights = locked(&self.flights, 3);
            #[cfg(feature = "diagnostics")]
            SNAP_STATS[11].fetch_add(flights.0.len() as u64, Ordering::Relaxed);
            flights.declare(range, PREPARED.load(Ordering::Relaxed));
        }
        if pending.contains(&range) {
            if !pending.closed(&range) || self.card.is_some() {
                return;
            }
            pending.mark_open(&range);
        }
        if self.card.is_some() {
            pending.push(range);
            return;
        }
        let (from, to) = self.inside(address, len);
        let mut blocked = Vec::new();
        for &(a, e) in pending.iter() {
            if e <= address || a >= address + len || (a, e) == range || pending.closed(&(a, e)) {
                continue;
            }
            blocked.push(self.inside(a, e - a));
        }
        let parts = uncovered_parts(from, to, blocked);
        pending.push(range);
        let taken: usize = parts.iter().map(|&(from, to)| to.saturating_sub(from)).sum();
        BACK_CLASS[usize::from(!self.window)].fetch_add(taken as u64, Ordering::Relaxed);
        let total = self.len as usize;
        let mut before = locked(&self.before, 4);
        #[cfg(feature = "diagnostics")]
        let made = std::time::Instant::now();
        let snapshot = before.get_or_insert_with(|| {
            #[cfg(feature = "diagnostics")]
            SNAP_STATS[6].fetch_add(1, Ordering::Relaxed);
            pooled(total)
        });
        #[cfg(feature = "diagnostics")]
        SNAP_STATS[7].fetch_add(made.elapsed().as_micros() as u64, Ordering::Relaxed);
        let at = snapshot.as_mut_ptr() as usize;
        #[cfg(feature = "diagnostics")]
        SNAP_STATS[10].fetch_add(taken as u64, Ordering::Relaxed);
        let mut snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
        let data = self.data as usize;
        snaps.extend(parts.into_iter().filter(|&(from, to)| from < to).map(|(from, to)| (data + from, at + from, to - from)));
    }

    pub(crate) fn copy_back_with(&self, address: usize, len: usize, found: Vec<(usize, usize)>) -> usize {
        let _zone = kelvaroq_tracy::zone!("what shaders wrote: copy back");
        if self.direct.is_some() {
            let (from, to) = self.inside(address, len);
            crate::memory::hybrid::direct_reads::written(self.start as usize + from, to.saturating_sub(from));
            return 0;
        }
        if self.owned {
            return 0;
        }
        let snapshot = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let mut written = 0;
        let (from, to) = self.inside(address, len);
        let start = self.start as usize;
        self.compared(from, to);
        if let Some(before) = &*snapshot
            && from < to
        {
            let before = unsafe { std::slice::from_raw_parts(before.as_ptr().add(from), to - from) };
            let differing = found;
            #[cfg(feature = "diagnostics")]
            let syncing = {
                use crate::diag::copy_counts::{C, add};
                add(C::BackDiffer, differing.len() as u64);
                std::time::Instant::now()
            };
            self.opening(differing.iter().copied());
            let (mut title, mut runs) = (Vec::new(), Vec::new());
            for (at, n) in differing {
                let host = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), n) };
                let old = &before[at - from..at - from + n];
                let read = |first: usize, title: &mut [u8]| crate::host::read_into((start + at + first) as *const u8, title);
                let Some(first) = back_piece(host, old, &mut title, &mut runs, read) else {
                    continue;
                };
                written += store_runs(start + at + first, &title, &runs, None);
            }
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::BackSyncUs, syncing.elapsed().as_micros() as u64);
        }
        written
    }

    fn compared(&self, from: usize, to: usize) {
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::add(crate::diag::copy_counts::C::BackCompared, (to - from) as u64);
        let (bytes, ranges) = if self.window { (2, 5) } else { (3, 6) };
        BACK_CLASS[bytes].fetch_add((to - from) as u64, Ordering::Relaxed);
        BACK_CLASS[ranges].fetch_add(1, Ordering::Relaxed);
        if !self.window && self.len >= 1 << 20 {
            BACK_CLASS[4].fetch_add((to - from) as u64, Ordering::Relaxed);
        }
    }

    pub(crate) fn relay_compared(&self, address: usize, len: usize) {
        let (from, to) = self.inside(address, len);
        if self.direct.is_some() {
            crate::memory::hybrid::direct_reads::written(self.start as usize + from, to.saturating_sub(from));
            return;
        }
        self.compared(from, to);
    }

    pub(crate) fn relay_merge(&self, at: usize, n: usize, now: &mut Vec<u8>, title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        if self.card.is_some() || self.owned || n == 0 || at + n > self.len as usize {
            return 0;
        }
        let mut snapshot = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let Some(before) = snapshot.as_mut() else {
            let (id, start) = (self.id, self.start as usize);
            race(4, || format!("copy {id}: merge of {:#x}+{n:#x} found no snapshot", start + at));
            return 0;
        };
        now.clear();
        now.reserve(n);
        unsafe {
            std::ptr::copy_nonoverlapping(self.data.add(at), now.as_mut_ptr(), n);
            now.set_len(n);
        }
        let held = unsafe { std::slice::from_raw_parts_mut(before.as_mut_ptr().add(at), n) };
        let Some(first) = first_difference(now, held) else {
            return 0;
        };
        let last = last_difference(now, held).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (now, held) = (&now[first..=last], &mut held[first..=last]);
        title.clear();
        title.resize(n, 0);
        if !crate::host::read_into((start + at) as *const u8, title) {
            let id = self.id;
            race(5, || format!("copy {id}: merge of {:#x}+{n:#x} left, title memory not there", start + at));
            return 0;
        }
        land_stretch(start + at, now, held, title, &[(0, n)], keep_unstored())
    }

    pub(crate) fn copy_back_done(&self, ranges: &[(usize, usize)]) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let free = self.flights.lock().unwrap_or_else(|e| e.into_inner()).done(ranges);
        let free: std::collections::HashSet<(usize, usize)> = free.into_iter().collect();
        pending.retain(|r| !free.contains(r));
        if !pending.is_empty() || self.card.is_some() {
            return;
        }
        let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bytes) = before.take() {
            drop(before);
            {
                let (lo, hi) = (bytes.as_ptr() as usize, bytes.as_ptr() as usize + bytes.capacity());
                let snaps = SNAPS.lock().unwrap_or_else(|e| e.into_inner());
                let noted = snaps.iter().filter(|&&(_, to, _)| to >= lo && to < hi).count();
                if noted > 0 {
                    let (id, start) = (self.id, self.start);
                    race(2, || format!("copy {id} at {start:#x}: snapshot given back with {noted} parts noted, {} ranges released now", ranges.len()));
                }
            }
            give_back(bytes);
        }
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn holds(&self, range: (usize, usize)) -> bool {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).contains(&range)
    }

    pub(crate) fn writes_pending(&self) -> bool {
        !self.pending.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    pub(crate) fn stale_why(&self, address: usize, len: usize) -> Option<usize> {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return None;
        }
        let busy: Vec<(usize, usize)> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(a, e)| a < to && e > from)
            .map(|&(a, e)| (a.max(from), e.min(to)))
            .collect();
        if busy.is_empty() {
            return None;
        }
        if self.watched.load(Ordering::Relaxed) == NOT_WATCHED {
            return Some(0);
        }
        let base = start / PAGE;
        let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        busy.into_iter().find_map(|(a, e)| match crate::memory::watch::asked(a, e) {
            Some((_, written)) => written
                .into_iter()
                .any(|(page, write)| page >= base && copied.get(page - base).is_none_or(|&at| at == 0 || write > at))
                .then_some(2),
            None => Some(1),
        })
    }

    pub(crate) fn merge_under_writes(&self, address: usize, len: usize, runs_left: &mut usize) -> bool {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to || self.owned {
            return false;
        }
        let busy: Vec<(usize, usize)> = {
            let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending
                .iter()
                .filter(|&&(a, e)| a < to && e > from && !pending.closed(&(a, e)))
                .map(|&(a, e)| (a.max(from), e.min(to)))
                .collect()
        };
        if busy.is_empty() {
            return false;
        }
        if self.watched.load(Ordering::Relaxed) == NOT_WATCHED {
            MERGE_SETTLES[0].fetch_add(1, Ordering::Relaxed);
            return true;
        }
        let base = start / PAGE;
        let mut title = vec![0u8; PAGE];
        for (a, e) in busy {
            let Some((now, written)) = crate::memory::watch::writes(a, e) else {
                MERGE_SETTLES[1].fetch_add(1, Ordering::Relaxed);
                return true;
            };
            let stale: Vec<usize> = {
                let copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                written
                    .into_iter()
                    .filter(|&(page, write)| page >= base && copied.get(page - base).is_none_or(|&at| at == 0 || write > at))
                    .map(|(page, _)| page)
                    .collect()
            };
            for page in stale {
                let (lo, hi) = ((page * PAGE).max(a), ((page + 1) * PAGE).min(e));
                if lo >= hi {
                    continue;
                }
                let n = hi - lo;
                let title = &mut title[..n];
                let mut before = self.before.lock().unwrap_or_else(|e| e.into_inner());
                let _census = super::census_paths::scope(super::census_paths::Caller::Refresh);
                if !crate::host::read_into(lo as *const u8, title) {
                    continue;
                }
                MERGED[0].fetch_add(1, Ordering::Relaxed);
                let at = lo - start;
                if self.card.is_some() {
                    let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), n) };
                    let runs = changed_runs(title, held);
                    if runs.len() > *runs_left {
                        MERGE_SETTLES[3].fetch_add(1, Ordering::Relaxed);
                        return true;
                    }
                    *runs_left -= runs.len();
                    for (r, m) in runs {
                        held[r..r + m].copy_from_slice(&title[r..r + m]);
                        self.card_changed(at + r, at + r + m);
                        MERGED[1].fetch_add(1, Ordering::Relaxed);
                        MERGED[2].fetch_add(m as u64, Ordering::Relaxed);
                    }
                } else {
                    let Some(snapshot) = before.as_mut() else {
                        MERGE_SETTLES[2].fetch_add(1, Ordering::Relaxed);
                        return true;
                    };
                    let held = unsafe { std::slice::from_raw_parts_mut(snapshot.as_mut_ptr().add(at), n) };
                    for (r, m) in changed_runs(title, held) {
                        unsafe { std::ptr::copy_nonoverlapping(title.as_ptr().add(r), self.data.add(at + r), m) };
                        held[r..r + m].copy_from_slice(&title[r..r + m]);
                        MERGED[1].fetch_add(1, Ordering::Relaxed);
                        MERGED[2].fetch_add(m as u64, Ordering::Relaxed);
                    }
                }
                drop(before);
                if (page * PAGE).max(start) >= a && ((page + 1) * PAGE).min(end) <= e {
                    let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(at) = copied.get_mut(page - base) {
                        *at = now;
                    }
                }
            }
        }
        false
    }

    pub(crate) fn update(&self, address: usize, len: usize) -> usize {
        let _zone = kelvaroq_tracy::zone_fine!("mirror: bring a range up to date");
        if self.owned {
            return 0;
        }
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (address.max(start), (address + len).min(end));
        if from >= to {
            return 0;
        }
        let mut busy: Vec<(usize, usize)> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .filter(|&(a, e)| a < to && e > from)
            .collect();
        #[cfg(feature = "diagnostics")]
        if !busy.is_empty() && crate::diag::refresh_asks::on() {
            let left: usize = outside(from, to, busy.clone()).iter().map(|r| r.1 - r.0).sum();
            crate::diag::refresh_asks::busy(to - from - left);
        }
        #[cfg(feature = "diagnostics")]
        if crate::memory::regions::meets_wc_heap(from, to - from) {
            crate::memory::wc_heap::final_ranges::refresh(&self.held, &outside(from, to, busy.clone()));
        }
        if crate::memory::finals::touches(from, to) {
            if let Some(bytes) = self.update_final(&outside(from, to, busy.clone())) {
                return bytes;
            }
        }
        if !busy.is_empty() {
            busy.sort_unstable();
            let mut gaps = Vec::new();
            let mut at = from;
            for (a, e) in busy {
                if a > at {
                    gaps.push((at, a));
                }
                at = at.max(e);
            }
            if at < to {
                gaps.push((at, to));
            }
            #[cfg(feature = "diagnostics")]
            {
                GAPS[0].fetch_add(1, Ordering::Relaxed);
                GAPS[1].fetch_add(gaps.len() as u64, Ordering::Relaxed);
            }
            return gaps.into_iter().map(|(a, e)| self.update_free(a, e)).sum();
        }
        self.update_free(from, to)
    }

    fn update_final(&self, gaps: &[(usize, usize)]) -> Option<usize> {
        let mut any = false;
        let mut bytes = 0;
        let mut pieces: Vec<(usize, usize, (usize, usize))> = Vec::new();
        for &(from, to) in gaps {
            let once = |a: usize, b: usize| {
                #[cfg(feature = "diagnostics")]
                crate::memory::regions::why(a, b, crate::memory::regions::Why::Final);
                self.copy(a, b)
            };
            match crate::memory::finals::refresh(&self.held, from, to, crate::memory::finals::Path::Refresh, once) {
                Some((plain, copied)) => {
                    any = true;
                    bytes += copied;
                    pieces.extend(plain.into_iter().map(|(a, b)| (a, b, (from, to))));
                }
                None => pieces.push((from, to, (from, to))),
            }
        }
        if !any {
            return None;
        }
        #[cfg(feature = "diagnostics")]
        if crate::diag::refresh_asks::on() {
            let all: usize = gaps.iter().map(|g| g.1 - g.0).sum();
            let plain: usize = pieces.iter().map(|p| p.1 - p.0).sum();
            crate::diag::refresh_asks::finals(all - plain);
        }
        Some(bytes + self.update_pieces(&pieces))
    }

    fn update_pieces(&self, pieces: &[(usize, usize, (usize, usize))]) -> usize {
        let mut bytes = 0;
        let mut i = 0;
        while i < pieces.len() {
            let span = pieces[i].2;
            let mut k = i + 1;
            while k < pieces.len() && pieces[k].2 == span && pieces[k].0 / PAGE <= (pieces[k - 1].1 - 1) / PAGE + 1 {
                k += 1;
            }
            let group: Vec<(usize, usize)> = pieces[i..k].iter().map(|&(a, b, _)| (a, b)).collect();
            i = k;
            let (first, last) = (group[0].0, group[group.len() - 1].1);
            if self.watched.load(Ordering::Relaxed) != NOT_WATCHED {
                #[cfg(feature = "diagnostics")]
                let asking = std::time::Instant::now();
                if let Some((now, written)) = crate::memory::watch::writes(first, last) {
                    self.watched.store(1, Ordering::Relaxed);
                    #[cfg(feature = "diagnostics")]
                    {
                        crate::memory::watch::observe(first, last);
                        let us = asking.elapsed().as_micros() as u64;
                        crate::memory::regions::asked(first, us);
                        crate::diag::refresh_asks::asked(first, last, us);
                    }
                    let copied = self.copy_stale_pieces(&group, span, now, &written);
                    #[cfg(feature = "diagnostics")]
                    {
                        use crate::diag::copy_counts::{C, add};
                        let asked: usize = group.iter().map(|r| r.1 - r.0).sum();
                        add(C::Checked, asked as u64);
                        add(C::Unchanged, asked.saturating_sub(copied) as u64);
                    }
                    bytes += copied;
                    continue;
                }
                self.watched.store(NOT_WATCHED, Ordering::Relaxed);
            }
            bytes += group.iter().map(|&(a, b)| self.update_free(a, b)).sum::<usize>();
        }
        bytes
    }

    fn copy_stale_pieces(&self, pieces: &[(usize, usize)], span: (usize, usize), now: u64, written: &[(usize, u64)]) -> usize {
        let base = self.start as usize / PAGE;
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let first = pieces[0].0 / PAGE;
        let last = (pieces[pieces.len() - 1].1 - 1) / PAGE;
        let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let mut writes = written.iter().skip_while(|&&(p, _)| p < first).peekable();
        let mut stale: Vec<Option<bool>> = Vec::with_capacity(last + 1 - first);
        for page in first..=last {
            let write = match writes.peek() {
                Some(&&(p, w)) if p == page => {
                    writes.next();
                    w
                }
                _ => 0,
            };
            let at = &mut copied[page - base];
            if *at == 0 || write > *at {
                stale.push(Some(*at == 0));
                if (page * PAGE).max(start) >= span.0 && ((page + 1) * PAGE).min(end) <= span.1 {
                    *at = now;
                }
            } else {
                stale.push(None);
            }
        }
        let mut bytes = 0;
        for &(a, b) in pieces {
            let mut run: Option<usize> = None;
            let (lo, hi) = (a / PAGE, (b - 1) / PAGE);
            for page in lo..=hi + 1 {
                let is_stale = page <= hi && stale[page - first].is_some();
                #[cfg(feature = "diagnostics")]
                if let Some(Some(never)) = (page <= hi).then(|| stale[page - first]) {
                    let (x, y) = ((page * PAGE).max(a), ((page + 1) * PAGE).min(b));
                    crate::memory::regions::why(x, y, if never { crate::memory::regions::Why::First } else { crate::memory::regions::Why::Written });
                    crate::diag::refresh_asks::said(y - x);
                }
                if is_stale {
                    run.get_or_insert(page);
                } else if let Some(r) = run.take() {
                    bytes += self.copy((r * PAGE).max(a), (page * PAGE).min(b));
                }
            }
        }
        bytes
    }

    fn update_free(&self, from: usize, to: usize) -> usize {
        if self.watched.load(Ordering::Relaxed) != NOT_WATCHED {
            #[cfg(feature = "diagnostics")]
            let asking = std::time::Instant::now();
            if let Some((now, written)) = crate::memory::watch::writes(from, to) {
                self.watched.store(1, Ordering::Relaxed);
                #[cfg(feature = "diagnostics")]
                {
                    crate::memory::watch::observe(from, to);
                    let us = asking.elapsed().as_micros() as u64;
                    crate::memory::regions::asked(from, us);
                    crate::diag::refresh_asks::asked(from, to, us);
                }
                let copied = self.copy_stale(from, to, now, &written);
                #[cfg(feature = "diagnostics")]
                {
                    use crate::diag::copy_counts::{C, add};
                    add(C::Checked, (to - from) as u64);
                    add(C::Unchanged, (to - from).saturating_sub(copied) as u64);
                }
                return copied;
            }
            self.watched.store(NOT_WATCHED, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::add(crate::diag::copy_counts::C::WholeBytes, (to - from) as u64);
        #[cfg(feature = "diagnostics")]
        crate::diag::refresh_asks::whole(to - from);
        #[cfg(feature = "diagnostics")]
        let started = std::time::Instant::now();
        #[cfg(feature = "diagnostics")]
        crate::memory::regions::why(from, to, crate::memory::regions::Why::Unwatched);
        self.copy(from, to);
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::whole(from, to - from, started.elapsed().as_micros() as u64);
        to - from
    }

    fn copy_stale(&self, from: usize, to: usize, now: u64, written: &[(usize, u64)]) -> usize {
        let base = self.start as usize / PAGE;
        let mut copied = self.copied.lock().unwrap_or_else(|e| e.into_inner());
        let mut writes = written.iter().peekable();
        let (mut bytes, mut run) = (0, None);
        let last = (to - 1) / PAGE;
        for page in from / PAGE..=last {
            let write = match writes.peek() {
                Some(&&(p, w)) if p == page => {
                    writes.next();
                    w
                }
                _ => 0,
            };
            let at = &mut copied[page - base];
            if *at == 0 || write > *at {
                #[cfg(feature = "diagnostics")]
                {
                    let (x, y) = ((page * PAGE).max(from), ((page + 1) * PAGE).min(to));
                    crate::memory::regions::why(x, y, if *at == 0 { crate::memory::regions::Why::First } else { crate::memory::regions::Why::Written });
                    crate::diag::refresh_asks::said(y - x);
                }
                let (start, end) = (self.start as usize, (self.start + self.len) as usize);
                if (page * PAGE).max(start) >= from && ((page + 1) * PAGE).min(end) <= to {
                    *at = now;
                }
                run.get_or_insert(page);
            } else if let Some(first) = run.take() {
                bytes += self.copy((first * PAGE).max(from), (page * PAGE).min(to));
            }
        }
        if let Some(first) = run {
            bytes += self.copy((first * PAGE).max(from), ((last + 1) * PAGE).min(to));
        }
        bytes
    }

    fn copy(&self, from: usize, to: usize) -> usize {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let (from, to) = (from.max(start), to.min(end));
        #[cfg(feature = "diagnostics")]
        if from < to {
            crate::memory::regions::read(from, to);
        }
        let at = unsafe { self.data.add(from - start) };
        let _census = super::census_paths::scope(super::census_paths::Caller::Refresh);
        crate::host::copy_mapped(at, from as *const u8, to - from, false);
        self.card_changed(from - start, to - start);
        to - from
    }

    pub(crate) fn take_exact(&self, ranges: &[(usize, usize)]) -> (usize, usize, usize) {
        if self.owned {
            return (0, 0, 0);
        }
        let ranges = self.cut(ranges);
        let (Some(&(from, _)), Some(&(_, to))) = (ranges.first(), ranges.last()) else {
            return (0, 0, 0);
        };
        let busy = self.busy(from, to);
        let free: Vec<(usize, usize)> = ranges.iter().flat_map(|&(lo, hi)| outside(lo, hi, busy.clone())).collect();
        let mut copied = 0;
        for &(lo, hi) in &free {
            let once = |a: usize, b: usize| {
                crate::memory::regions::why(a, b, crate::memory::regions::Why::Final);
                self.copy(a, b)
            };
            let plain = match crate::memory::finals::refresh(&self.held, lo, hi, crate::memory::finals::Path::BySize, once) {
                Some((plain, bytes)) => {
                    copied += bytes;
                    plain
                }
                None => vec![(lo, hi)],
            };
            for (a, b) in plain {
                crate::memory::regions::why(a, b, crate::memory::regions::Why::BySize);
                copied += self.copy(a, b);
            }
        }
        let asked: usize = ranges.iter().map(|r| r.1 - r.0).sum();
        let free_bytes: usize = free.iter().map(|r| r.1 - r.0).sum();
        (ranges.len(), copied, asked - free_bytes)
    }

    fn cut(&self, ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        joined(ranges.iter().map(|&(a, b)| (a.max(start), b.min(end))).filter(|r| r.0 < r.1).collect())
    }

    fn busy(&self, from: usize, to: usize) -> Vec<(usize, usize)> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|&&(a, e)| a < to && e > from)
            .map(|&(a, e)| (a.max(from), e.min(to)))
            .collect()
    }

    pub(crate) fn carded(&self) -> bool {
        self.card.is_some()
    }

    fn card_changed(&self, from: usize, to: usize) {
        let Some(card) = &self.card else {
            return;
        };
        if from >= to {
            return;
        }
        let mut dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
        match dirty.last_mut() {
            Some(last) if from <= last.1 && to >= last.0 => *last = (last.0.min(from), last.1.max(to)),
            _ => dirty.push((from, to)),
        }
    }

    pub(crate) fn card_sides(&self) -> Option<(&ID3D12Resource, Option<ID3D12Resource>, u64)> {
        let card = self.card.as_ref()?;
        let before = card.before.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Some((&card.staging, before, card.size))
    }

    pub(crate) fn card_make_before(&self, make: impl FnOnce(u64) -> Option<ID3D12Resource>) -> bool {
        let Some(card) = &self.card else {
            return false;
        };
        let mut before = card.before.lock().unwrap_or_else(|e| e.into_inner());
        if before.is_some() {
            return false;
        }
        *before = make(card.size);
        if before.is_some() {
            card.hash_life.get_or_init(|| Life::begin(Source::Hash, card_hash_bytes(card.size)));
            CARD_BYTES[1].fetch_add(card_hash_bytes(card.size), Ordering::Relaxed);
        }
        before.is_some()
    }

    pub(crate) fn card_span(&self, address: usize, end: usize) -> Option<CardSpan> {
        let (from, to) = self.inside(address, end.saturating_sub(address));
        (from < to).then(|| card_span_of(self.start as usize, from, to))
    }

    pub(crate) fn card_run(&self, from: usize, to: usize) -> CardSpan {
        let to = to.min(self.len as usize);
        card_span_of(self.start as usize, from.min(to.saturating_sub(1)), to)
    }

    pub(crate) fn card_piece(&self, span: &CardSpan, i: u32) -> (usize, usize) {
        card_piece_of(self.start as usize, self.len as usize, span, i)
    }

    pub(crate) fn opening(&self, pieces: impl Iterator<Item = (usize, usize)>) {
        let start = self.start as usize;
        crate::memory::watch::opening(pieces.map(|(at, n)| (start + at, n)));
    }

    pub(crate) fn card_merge(&self, at: usize, gpu: &[u8], title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        if self.card.is_none() || at + gpu.len() > self.len as usize {
            return 0;
        }
        let old = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), gpu.len()) };
        let Some(first) = first_difference(gpu, old) else {
            return 0;
        };
        let last = last_difference(gpu, old).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (gpu, old) = (&gpu[first..=last], &mut old[first..=last]);
        title.clear();
        title.resize(n, 0);
        let mut written = 0;
        if crate::host::read_into((start + at) as *const u8, title) {
            let mut runs = Vec::new();
            merge_piece(gpu, old, title, 0, &mut runs);
            old.copy_from_slice(title);
            written = store_runs(start + at, title, &runs, None);
        } else {
            old.copy_from_slice(gpu);
        }
        self.card_changed(at, at + n);
        written
    }

    pub(crate) fn card_merge_relay(&self, at: usize, gpu: &[u8], fetched_after: u64, title: &mut Vec<u8>) -> usize {
        let start = self.start as usize;
        let Some(card) = &self.card else {
            return 0;
        };
        if at + gpu.len() > self.len as usize {
            return 0;
        }
        let _side = self.before.lock().unwrap_or_else(|e| e.into_inner());
        let held = unsafe { std::slice::from_raw_parts_mut(self.data.add(at), gpu.len()) };
        let Some(first) = first_difference(gpu, held) else {
            return 0;
        };
        let last = last_difference(gpu, held).unwrap_or(first);
        let (at, n) = (at + first, last + 1 - first);
        let (gpu, held) = (&gpu[first..=last], &mut held[first..=last]);
        let skip: Vec<(usize, usize)> = {
            let dirty = card.dirty.lock().unwrap_or_else(|e| e.into_inner());
            let sent = card.sent.lock().unwrap_or_else(|e| e.into_inner());
            dirty
                .iter()
                .copied()
                .chain(sent.iter().filter(|s| s.2 > fetched_after).map(|s| (s.0, s.1)))
                .filter(|&(a, b)| a < at + n && b > at)
                .collect()
        };
        title.clear();
        title.resize(n, 0);
        let mapped = crate::host::read_into((start + at) as *const u8, title);
        let parts: Vec<(usize, usize)> =
            outside(at, at + n, skip).into_iter().map(|(a, b)| (a - at, b - at)).collect();
        if mapped {
            return land_stretch(start + at, gpu, held, title, &parts, keep_unstored());
        }
        let mut runs = Vec::new();
        for &(a, b) in &parts {
            merge_piece(&gpu[a..b], &held[a..b], &mut title[a..b], a, &mut runs);
            held[a..b].copy_from_slice(&gpu[a..b]);
        }
        if !runs.is_empty() {
            let id = self.id;
            race(5, || format!("copy {id} (card): merge of {:#x}+{n:#x} into its CPU side only, title memory not there", start + at));
        }
        0
    }
}

#[cfg(feature = "diagnostics")]
impl Shadow {
    pub(crate) fn placement(&self) -> &'static str {
        if self.pieces {
            "pieces"
        } else if self.uploaded.is_some() {
            "uploaded"
        } else if self.fed {
            "fed"
        } else if self.direct.is_some() {
            "in place"
        } else if self.owned {
            "owned"
        } else if self.card.is_some() {
            "card"
        } else if self.window {
            "pcw"
        } else {
            "pcb"
        }
    }
}

struct Entry<C = Arc<Shadow>> {
    end: u64,
    shadow: Option<C>,
    taken: bool,
    upload: bool,
    object: Option<Arc<crate::memory::buffer_objects::Object>>,
    trimmed: u64,
    back: bool,
}

static BUFFERS: RwLock<BTreeMap<(u64, usize), Entry>> = RwLock::new(BTreeMap::new());

type Buffers = BTreeMap<(u64, usize), Entry>;

fn buffers() -> std::sync::RwLockReadGuard<'static, Buffers> {
    census::read(&BUFFERS, false)
}

fn buffers_mut(cause: Cause) -> std::sync::RwLockWriteGuard<'static, Buffers> {
    let map = BUFFERS.write().unwrap_or_else(|e| e.into_inner());
    OPENED.fetch_add(1, Ordering::Release);
    census::opened(cause);
    map
}

static OPENED: AtomicU64 = AtomicU64::new(0);

struct Kept {
    opened: u64,
    from: u64,
    until: u64,
    end: u64,
    copy: std::rc::Rc<Arc<Shadow>>,
}

pub(crate) enum Found {
    Kept(std::rc::Rc<Arc<Shadow>>),
    Shared(Arc<Shadow>),
}

impl std::ops::Deref for Found {
    type Target = Arc<Shadow>;

    fn deref(&self) -> &Arc<Shadow> {
        match self {
            Found::Kept(copy) => copy,
            Found::Shared(copy) => copy,
        }
    }
}

impl Found {
    pub(crate) fn shared(self) -> Arc<Shadow> {
        match self {
            Found::Kept(copy) => Arc::clone(&copy),
            Found::Shared(copy) => copy,
        }
    }
}

const KEPT: usize = 4;

thread_local! {
    static KEPT_ANSWERS: std::cell::RefCell<(Vec<Kept>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

#[cfg(feature = "diagnostics")]
static KEPT_ASKS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

#[cfg(feature = "diagnostics")]
static OPENED_SEEN: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
pub(crate) fn kept_report(frames: f64) {
    let n = |k: usize| KEPT_ASKS[k].swap(0, Ordering::Relaxed) as f64 / frames;
    let opened = OPENED.load(Ordering::Relaxed);
    tracing::debug!(
        "the fed heap's copy found by address per frame: {:.0} by an answer the thread kept, {:.0} by the table \
         of title buffers; the table opened for a change {:.1} times a frame; copies made and let go, another \
         thread's stored first or the buffer changed, {:.2} a frame",
        n(0),
        n(1),
        opened.abs_diff(OPENED_SEEN.swap(opened, Ordering::Relaxed)) as f64 / frames,
        LOST.swap(0, Ordering::Relaxed) as f64 / frames
    );
}

fn kept<R>(address: u64, end: u64, f: impl FnOnce(&std::rc::Rc<Arc<Shadow>>) -> R) -> Option<R> {
    if answers::enabled() {
        return answers::cached(address, end).as_ref().map(f);
    }
    let opened = OPENED.load(Ordering::Acquire);
    KEPT_ANSWERS.with_borrow(|(kept, _)| {
        kept.iter()
            .find(|k| k.opened == opened && k.from <= address && address < k.until && end <= k.end)
            .map(|k| f(&k.copy))
    })
}

fn keep(answer: Kept) {
    KEPT_ANSWERS.with_borrow_mut(|(kept, next)| {
        kept.retain(|k| k.opened == answer.opened);
        if kept.len() < KEPT {
            kept.push(answer);
        } else {
            *next %= KEPT;
            kept[*next] = answer;
            *next = (*next + 1) % KEPT;
        }
    });
}

pub(crate) enum Registered {
    Mirrored,
    Taken(bool),
    Uploaded(Arc<crate::memory::buffer_objects::Object>),
}

pub(crate) fn register(resource: usize, start: u64, len: u64) {
    let class = crate::memory::wc_heap::final_ranges::registering(start as usize, len as usize);
    insert(resource, start, len, class);
}

pub(crate) fn register_object(object: Arc<crate::memory::buffer_objects::Object>) {
    let (start, len) = (object.start as u64, object.len as u64);
    insert(0, start, len, Registered::Uploaded(object));
}

pub(crate) fn meets_registered(start: usize, len: usize) -> bool {
    let (start, end) = (start as u64, (start + len.max(1)) as u64);
    buffers().range(..(end, 0)).rev().take(256).any(|(_, e)| e.end > start)
}

fn insert(resource: usize, start: u64, len: u64, class: Registered) {
    let end = start + len;
    let take = match class {
        Registered::Taken(data) => Some(data),
        _ => None,
    };
    let uploaded = matches!(class, Registered::Uploaded(_));
    let mut stale: Vec<Arc<Shadow>> = Vec::new();
    let mut told = end;
    {
        let mut map = buffers_mut(Cause::Register);
        if !uploaded
            && crate::memory::buffer_objects::any()
            && map
                .range(..(end, 0))
                .rev()
                .take(256)
                .any(|(_, e)| e.end > start && e.object.as_ref().is_some_and(|o| o.in_class()))
        {
            crate::memory::buffer_objects::registered_over(start as usize, len as usize);
        }
        if take.is_some() || uploaded {
            let over: Vec<(u64, usize)> = map
                .range(..(end, 0))
                .rev()
                .take(256)
                .filter(|(k, e)| e.end > start && (k.1 != resource || uploaded))
                .map(|(k, _)| *k)
                .collect();
            for key in over {
                let gone = answers::remove(&mut map, key);
                if let Some(entry) = &gone {
                    crate::submission::descriptor::stage::changed(key.0, entry.end);
                }
                let gone = gone.and_then(|e| e.shadow);
                if take.is_some() {
                    crate::memory::wc_heap::final_ranges::stale_entry(gone.is_some());
                }
                stale.extend(gone);
            }
        }
        let (taken, upload, object) = match class {
            Registered::Mirrored => (false, false, None),
            Registered::Taken(data) => (true, data, None),
            Registered::Uploaded(object) => (false, false, Some(object)),
        };
        let entry = Entry { end, shadow: None, taken, upload, object, trimmed: 0, back: false };
        let _edit = answers::changing(&map, (start, resource), end, Cause::Register);
        if let Some(old_end) = put_entry(&mut map, (start, resource), entry, &mut stale) {
            told = told.max(old_end);
        }
        crate::submission::descriptor::stage::changed(start, told);
    }
    for shadow in stale {
        retire_buffer(shadow);
    }
    if take.is_some() {
        let windows = {
            let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
            loose.range((start.saturating_sub(WINDOW), 0)..(end, 0)).filter(|(k, _)| k.0 + k.1 > start).count()
        };
        for _ in 0..windows {
            crate::memory::regions::refused(crate::memory::regions::Refused::WindowBefore, start as usize, len as usize);
        }
    }
}

pub(crate) fn let_go_object(object: &Arc<crate::memory::buffer_objects::Object>) {
    let start = object.start as u64;
    let gone: Vec<Arc<Shadow>> = {
        let mut map = buffers_mut(Cause::Remove);
        let keys: Vec<(u64, usize)> = map
            .range((start, 0)..=(start, usize::MAX))
            .filter(|(_, e)| e.object.as_ref().is_some_and(|o| Arc::ptr_eq(o, object)))
            .map(|(k, _)| *k)
            .collect();
        keys.into_iter()
            .filter_map(|k| answers::remove(&mut map, k))
            .filter_map(|e| {
                crate::submission::descriptor::stage::changed(start, e.end);
                e.shadow
            })
            .collect()
    };
    for shadow in gone {
        retire_buffer(shadow);
    }
}

const COLD_FRAMES: u64 = 64;
const HOT_FRAMES: u32 = 4;
const COLD_LEAST: u64 = 64 << 10;
const PASS_MOST: usize = 64;
const SMALL_CARD_COLD_PASS_MOST: usize = PASS_MOST * 2;

fn cold_pass_most(small_card: bool) -> usize {
    if small_card { SMALL_CARD_COLD_PASS_MOST } else { PASS_MOST }
}

// Direct reads trade card-local residency for access to the title's memory. When room returns, promote
// the resources most frequently used in the recent window first, rather than whichever addresses sort first.
type ColdCandidate = ((u64, usize), u64, u64);
type HotCandidate = ((u64, usize), u32, u64);

fn cold_order(a: &ColdCandidate, b: &ColdCandidate) -> std::cmp::Ordering {
    b.1.cmp(&a.1).then_with(|| b.2.cmp(&a.2)).then_with(|| a.0.cmp(&b.0))
}

fn hot_order(a: &HotCandidate, b: &HotCandidate) -> std::cmp::Ordering {
    b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)).then_with(|| a.0.cmp(&b.0))
}

// Retain the best candidates before sorting them. This matches a full sort followed by truncate,
// without sorting the entire buffer map when it is large.
fn keep_best<T>(candidates: &mut Vec<T>, most: usize, mut order: impl FnMut(&T, &T) -> std::cmp::Ordering) {
    if candidates.len() > most {
        let _ = candidates.select_nth_unstable_by(most, &mut order);
        candidates.truncate(most);
    }
    candidates.sort_unstable_by(order);
}

static DEMOTED: Mutex<std::collections::BTreeSet<u64>> = Mutex::new(std::collections::BTreeSet::new());

#[cfg(test)]
mod direct_pass_order_tests {
    use super::{ColdCandidate, HotCandidate, cold_order, direct_pass_needed, hot_order};

    #[test]
    fn idle_direct_pass_skips_the_buffer_map_without_pressure_or_direct_reads() {
        assert!(!direct_pass_needed(false, 0));
        assert!(direct_pass_needed(true, 0));
        assert!(direct_pass_needed(false, 1));
        assert!(direct_pass_needed(true, 1));
    }

    #[test]
    fn hot_promotions_prioritize_recent_frame_usage() {
        let mut candidates: Vec<HotCandidate> = vec![
            ((0x3000, 0), 4, 3),
            ((0x1000, 0), 8, 6),
            ((0x2000, 0), 8, 1),
            ((0x1000, 1), 8, 1),
        ];
        candidates.sort_unstable_by(hot_order);
        assert_eq!(
            candidates.iter().map(|candidate| candidate.0).collect::<Vec<_>>(),
            vec![(0x1000, 1), (0x2000, 0), (0x1000, 0), (0x3000, 0)]
        );
    }

    #[test]
    fn cold_demotions_free_larger_and_older_ranges_first() {
        let mut candidates: Vec<ColdCandidate> = vec![
            ((0x1000, 0), 4 << 20, 70),
            ((0x2000, 0), 8 << 20, 80),
            ((0x3000, 0), 8 << 20, 100),
            ((0x1000, 1), 8 << 20, 100),
        ];
        super::keep_best(&mut candidates, 4, cold_order);
        assert_eq!(
            candidates.iter().map(|candidate| candidate.0).collect::<Vec<_>>(),
            vec![(0x1000, 1), (0x3000, 0), (0x2000, 0), (0x1000, 0)]
        );
    }

    #[test]
    fn small_cards_expand_only_the_cold_demotion_batch() {
        assert_eq!(super::cold_pass_most(false), super::PASS_MOST);
        assert_eq!(super::cold_pass_most(true), super::PASS_MOST * 2);
    }

    #[test]
    fn small_card_trim_batches_grow_without_shortening_idle_grace() {
        use crate::memory::card_budget::trim::rules::Tier;

        assert_eq!(Tier::Calm.pass_for(true), Tier::Calm.pass());
        for tier in [Tier::Steady, Tier::Expected, Tier::Critical] {
            let ordinary = tier.pass();
            let small = tier.pass_for(true);
            assert_eq!(small.idle_ms, ordinary.idle_ms);
            assert_eq!(small.idle_frames, ordinary.idle_frames);
            assert_eq!(small.most, ordinary.most * 2);
            assert_eq!(small.most_bytes, ordinary.most_bytes * 2);
        }

        let ordinary = Tier::Over.pass();
        let small = Tier::Over.pass_for(true);
        assert_eq!(small.idle_ms, ordinary.idle_ms);
        assert_eq!(small.idle_frames, ordinary.idle_frames);
        assert_eq!(small.most, ordinary.most * 2);
        assert_eq!(small.most_bytes, 512 << 20);
    }

    #[test]
    fn bounded_selection_matches_full_sort_for_cold_and_hot_candidates() {
        let cold: Vec<ColdCandidate> = (0..131)
            .map(|i| ((i as u64 * 17, i as usize % 7), (i % 11) as u64 * (1 << 20), (i * 3 % 97) as u64))
            .collect();
        let mut expected_cold = cold.clone();
        expected_cold.sort_unstable_by(cold_order);
        expected_cold.truncate(64);
        let mut selected_cold = cold;
        super::keep_best(&mut selected_cold, 64, cold_order);
        assert_eq!(selected_cold, expected_cold);

        let hot: Vec<HotCandidate> = (0..131)
            .map(|i| ((i as u64 * 19, i as usize % 5), (i % 9) as u32, (i * 5 % 101) as u64))
            .collect();
        let mut expected_hot = hot.clone();
        expected_hot.sort_unstable_by(hot_order);
        expected_hot.truncate(64);
        let mut selected_hot = hot;
        super::keep_best(&mut selected_hot, 64, hot_order);
        assert_eq!(selected_hot, expected_hot);
    }
}

static MOVES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn direct_moves() -> [u64; 2] {
    std::array::from_fn(|i| MOVES[i].load(Ordering::Relaxed))
}

fn direct_pass_needed(pressure_short: bool, in_place_bytes: u64) -> bool {
    pressure_short || in_place_bytes != 0
}

pub(crate) fn direct_pass() {
    if !crate::memory::hybrid::direct_reads::on() {
        return;
    }
    let short = crate::memory::card_budget::room_short(0);
    if !direct_pass_needed(short, crate::memory::hybrid::direct_reads::in_place_bytes()) {
        return;
    }
    let frame = crate::submission::frame::current();
    let (mut cold, mut hot): (Vec<ColdCandidate>, Vec<HotCandidate>) = (Vec::new(), Vec::new());
    {
        let map = buffers();
        for (key, entry) in map.iter() {
            let Some(shadow) = &entry.shadow else { continue };
            if shadow.uploaded.is_none() || !entry.object.as_ref().is_some_and(|o| o.in_class()) {
                continue;
            }
            let (frames, age) = shadow.asked_lately(frame);
            if shadow.direct.is_some() {
                if frames >= HOT_FRAMES || !short {
                    hot.push((*key, frames, age));
                }
            } else if short && shadow.len >= COLD_LEAST && age >= COLD_FRAMES {
                cold.push((*key, shadow.len, age));
            }
        }
    }
    if cold.is_empty() && hot.is_empty() {
        return;
    }
    keep_best(&mut cold, cold_pass_most(crate::memory::ballast::small_card()), cold_order);
    keep_best(&mut hot, PASS_MOST, hot_order);
    let gone: Vec<Arc<Shadow>> = {
        let mut map = buffers_mut(Cause::Reclass);
        let mut demoted = DEMOTED.lock().unwrap_or_else(|e| e.into_inner());
        let mut gone = Vec::new();
        for (key, moved_in) in cold.iter().map(|&(k, _, _)| (k, true)).chain(hot.iter().map(|&(k, _, _)| (k, false))) {
            let _edit = answers::changing(&map, key, key.0, Cause::Reclass);
            let Some(entry) = map.get_mut(&key) else { continue };
            let Some(shadow) = entry.shadow.take() else { continue };
            if moved_in {
                demoted.insert(key.0);
            } else {
                demoted.remove(&key.0);
            }
            MOVES[usize::from(!moved_in)].fetch_add(1, Ordering::Relaxed);
            crate::submission::descriptor::stage::changed(key.0, entry.end);
            gone.push(shadow);
        }
        gone
    };
    for shadow in gone {
        crate::host::retire(shadow);
    }
}

fn no_writes(card: &Card) -> bool {
    card.before.try_lock().is_ok_and(|before| before.is_none())
}

const GIVE_BACK_IDLE_MS: u64 = 5_000;
const GIVE_BACK_IDLE_FRAMES: u64 = 60;

static GIVEN_BACK: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn given_back() -> [u64; 2] {
    std::array::from_fn(|i| GIVEN_BACK[i].load(Ordering::Relaxed))
}

pub(crate) fn give_back_pass(goal: u64) -> [u64; 4] {
    let mut cold: Vec<((u64, usize), u64)> = Vec::new();
    {
        let map = buffers();
        for (key, entry) in map.iter() {
            let Some(shadow) = &entry.shadow else { continue };
            if !made_again_whole(shadow) {
                continue;
            }
            let used = shadow.used.load(Ordering::Relaxed);
            if crate::host::long_ago(used, GIVE_BACK_IDLE_MS, GIVE_BACK_IDLE_FRAMES) {
                cold.push((*key, used));
            }
        }
    }
    if cold.is_empty() {
        return [0; 4];
    }
    let candidates = cold.len() as u64;
    cold.sort_unstable_by_key(|&(_, used)| used);
    let (mut gone, mut bytes, mut lowered) = (Vec::new(), 0u64, 0u64);
    {
        let mut map = buffers_mut(Cause::Release);
        for (key, _) in cold {
            if bytes >= goal || gone.len() >= PASS_MOST {
                break;
            }
            let _edit = answers::changing(&map, key, key.0, Cause::Release);
            let Some(entry) = map.get_mut(&key) else { continue };
            let Some(shadow) = &entry.shadow else { continue };
            if !shadow.card.as_ref().is_some_and(no_writes) {
                continue;
            }
            if Arc::strong_count(shadow) > 1 || crate::host::references(&shadow.buffer) > 1 {
                if !shadow.lowered.swap(true, Ordering::Relaxed) && crate::memory::host_pools::cold_priority(&shadow.buffer, false) {
                    lowered += 1;
                }
                continue;
            }
            let Some(shadow) = entry.shadow.take() else { continue };
            bytes += shadow.len;
            crate::submission::descriptor::stage::changed(key.0, entry.end);
            gone.push(shadow);
        }
    }
    let moved = gone.len() as u64;
    GIVEN_BACK[0].fetch_add(moved, Ordering::Relaxed);
    GIVEN_BACK[1].fetch_add(bytes, Ordering::Relaxed);
    for shadow in gone {
        crate::host::retire(shadow);
    }
    [moved, bytes, lowered, candidates]
}

fn made_again_whole(shadow: &Shadow) -> bool {
    let Some(card) = &shadow.card else { return false };
    !(shadow.owned
        || shadow.window
        || shadow.taken
        || shadow.pieces
        || shadow.fed
        || shadow.uploaded.is_some()
        || shadow.readback.is_some()
        || shadow.direct.is_some()
        || !no_writes(card))
}

fn copy_held(shadow: &Arc<Shadow>) -> bool {
    Arc::strong_count(shadow) > 1 || crate::host::references(&shadow.buffer) > 1
}

pub(crate) fn trim_offer(ms: u64, frames: u64, out: &mut Vec<crate::memory::card_budget::trim::Candidate>) {
    let map = buffers();
    for (key, entry) in map.iter() {
        let Some(shadow) = &entry.shadow else { continue };
        if !made_again_whole(shadow) {
            continue;
        }
        let used = shadow.used.load(Ordering::Relaxed);
        if !crate::host::long_ago(used, ms, frames) {
            continue;
        }
        out.push(crate::memory::card_budget::trim::Candidate {
            kind: crate::memory::card_budget::trim::Kind::Buffer,
            key: [key.0, key.1 as u64],
            used,
            bytes: shadow.len,
            held: copy_held(shadow),
            back: entry.back,
        });
    }
}

pub(crate) fn trim_let_go(chosen: &[crate::memory::card_budget::trim::Candidate]) -> crate::memory::card_budget::trim::Gone {
    let now = crate::host::moment().max(1);
    let mut gone = crate::memory::card_budget::trim::Gone::none();
    let mut map = buffers_mut(Cause::Release);
    for c in chosen {
        let key = (c.key[0], c.key[1] as usize);
        let _edit = answers::changing(&map, key, key.0, Cause::Release);
        let Some(entry) = map.get_mut(&key) else { continue };
        let free = entry.shadow.as_ref().is_some_and(|s| {
            made_again_whole(s) && s.used.load(Ordering::Relaxed) == c.used && !copy_held(s)
        });
        if !free {
            continue;
        }
        let Some(shadow) = entry.shadow.take() else { continue };
        entry.trimmed = now;
        crate::submission::descriptor::stage::changed(key.0, entry.end);
        gone.push(shadow.len, shadow);
    }
    gone
}

pub(crate) fn object_written(object: &Arc<crate::memory::buffer_objects::Object>) -> crate::memory::buffer_objects::Closed {
    let start = object.start as u64;
    let shadow = {
        let map = buffers();
        map.range((start, 0)..=(start, usize::MAX))
            .find(|(_, e)| e.object.as_ref().is_some_and(|o| Arc::ptr_eq(o, object)))
            .and_then(|(_, e)| e.shadow.clone())
            .filter(|s| s.uploaded.is_some())
    };
    match shadow {
        Some(shadow) if shadow.direct.is_some() => crate::memory::buffer_objects::Closed::Sent,
        Some(shadow) => {
            let _census = super::census_paths::scope(super::census_paths::Caller::Object);
            owned_upload(&shadow, Upload::Written);
            crate::memory::buffer_objects::Closed::Sent
        }
        None => crate::memory::buffer_objects::Closed::BeforeUse,
    }
}

pub(crate) fn taken_written(start: u64) -> Option<bool> {
    let made = buffers()
        .range((start, 0)..=(start, usize::MAX))
        .map(|(_, e)| e)
        .find(|e| e.taken)
        .and_then(|e| e.shadow.clone().filter(|s| s.taken));
    if let Some(shadow) = made {
        owned_upload(&shadow, Upload::Written);
        return Some(true);
    }
    let shadow = {
        let mut map = buffers_mut(Cause::Store);
        let _edit = answers::uploading(&map, start);
        let entry = map.range_mut((start, 0)..=(start, usize::MAX)).map(|(_, e)| e).find(|e| e.taken)?;
        match &entry.shadow {
            Some(shadow) if shadow.taken => shadow.clone(),
            _ => {
                entry.upload = true;
                return Some(false);
            }
        }
    };
    owned_upload(&shadow, Upload::Written);
    Some(true)
}

pub(crate) fn readback_written(start: u64) -> bool {
    let shadow = {
        let mut map = buffers_mut(Cause::Store);
        let _edit = answers::uploading(&map, start);
        let Some(entry) = map.range_mut((start, 0)..=(start, usize::MAX)).map(|(_, e)| e).find(|e| e.taken) else {
            return false;
        };
        match &entry.shadow {
            Some(shadow) if shadow.readback.is_some() => shadow.clone(),
            _ => {
                entry.upload = true;
                return false;
            }
        }
    };
    owned_upload(&shadow, Upload::Readback);
    true
}

pub(crate) fn let_go_taken(start: u64) -> bool {
    let gone: Vec<Option<Arc<Shadow>>> = {
        let mut map = buffers_mut(Cause::Remove);
        let keys: Vec<(u64, usize)> =
            map.range((start, 0)..=(start, usize::MAX)).filter(|(_, e)| e.taken).map(|(k, _)| *k).collect();
        keys.into_iter()
            .filter_map(|k| answers::remove(&mut map, k))
            .map(|e| {
                crate::submission::descriptor::stage::changed(start, e.end);
                e.shadow
            })
            .collect()
    };
    let any = !gone.is_empty();
    for shadow in gone.into_iter().flatten() {
        retire_buffer(shadow);
    }
    any
}

#[derive(Clone, Copy)]
pub(crate) enum Upload {
    First,
    Written,
    Readback,
}

pub(crate) struct OwnedSend {
    pub(crate) copy: Arc<Shadow>,
    pub(crate) upload: ID3D12Resource,
    pub(crate) offset: u64,
    pub(crate) len: u64,
    arena: Option<usize>,
}

impl OwnedSend {
    pub(crate) fn own_buffer(&self) -> bool {
        self.arena.is_none()
    }
}

struct Sends {
    sends: Vec<OwnedSend>,
    staging: crate::memory::staging::Staging,
    seq: u64,
}

static OWNED_SENDS: Mutex<Sends> = Mutex::new(Sends {
    sends: Vec::new(),
    seq: 0,
    staging: crate::memory::staging::Staging::new("upload memory of buffer objects and taken buffers", crate::memory::buffer_objects::upload_memory),
});
static OWNED_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn sweep_uploads(now: u64) {
    if let Ok(mut sends) = OWNED_SENDS.try_lock() {
        sends.staging.sweep_idle(now);
    }
}

pub(crate) static OWNED_UPLOADS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn first_sends(
    len: u64,
    made: &mut Option<crate::memory::staging::Made>,
) -> Result<(std::sync::MutexGuard<'static, Sends>, crate::memory::staging::Piece), crate::memory::staging::Want> {
    let mut sends = OWNED_SENDS.lock().unwrap_or_else(|e| e.into_inner());
    let piece = sends.staging.cut_from(len, made)?;
    OWNED_WAITING.store(true, Ordering::Release);
    Ok((sends, piece))
}

fn owned_upload(shadow: &Arc<Shadow>, why: Upload) {
    if shadow.direct.is_some() {
        return;
    }
    if taken_upload::reads_unlocked(shadow, why) {
        taken_upload::send(shadow);
        return;
    }
    owned_upload_locked(shadow, why);
}

fn owned_upload_locked(shadow: &Arc<Shadow>, why: Upload) {
    let mut made: Option<crate::memory::staging::Made> = None;
    loop {
        let mut sends = crate::diag::lock_waits::lock(
            crate::diag::lock_waits::Lock::OwnedUploads,
            &OWNED_SENDS,
        );
        match sends.staging.cut_from(shadow.len, &mut made) {
            Ok(piece) => {
                owned_upload_held(sends, piece, shadow, why);
                drop(made);
                return;
            }
            Err(want) => {
                drop(sends);
                drop(made.take());
                match want.make() {
                    Some(m) => made = Some(m),
                    None => {
                        no_upload(shadow);
                        return;
                    }
                }
            }
        }
    }
}

fn no_upload(shadow: &Shadow) {
    if shadow.uploaded.is_some() {
        crate::memory::buffer_objects::no_upload();
    } else if OWNED_UPLOADS[4].fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(
            start = format_args!("{:#x}", shadow.start),
            len = shadow.len,
            "taken buffer: its bytes could not go up to its copy, no upload buffer"
        );
    }
}

fn owned_upload_held(
    mut sends: std::sync::MutexGuard<'static, Sends>,
    piece: crate::memory::staging::Piece,
    shadow: &Arc<Shadow>,
    why: Upload,
) {
    let len = shadow.len;
    let crate::memory::staging::Piece { buffer: upload, offset, data, arena } = piece;
    let into = unsafe { std::slice::from_raw_parts_mut(data, len as usize) };
    match &shadow.uploaded {
        Some(object) => {
            let why = match why {
                Upload::First => crate::memory::buffer_objects::Sent::First,
                Upload::Written | Upload::Readback => crate::memory::buffer_objects::Sent::Close,
            };
            #[cfg(feature = "diagnostics")]
            {
                let mut beside = vec![0u8; len as usize];
                if !crate::host::read_title(shadow.start as *const u8, &mut beside) {
                    beside.fill(0);
                }
                into.copy_from_slice(&beside);
                crate::memory::buffer_objects::sent(object, why, &beside);
            }
            #[cfg(not(feature = "diagnostics"))]
            {
                if !crate::host::read_title(shadow.start as *const u8, into) {
                    into.fill(0);
                }
                crate::memory::buffer_objects::sent(object, why, into);
            }
        }
        None => {
            if let Some(rb) = &shadow.readback {
                let mut beside = vec![0u8; len as usize];
                if !crate::host::read_title(shadow.start as *const u8, &mut beside) {
                    beside.fill(0);
                }
                into.copy_from_slice(&beside);
                crate::memory::copy_back::readbacks::sent_up(rb, &beside);
            } else if !crate::host::read_title(shadow.start as *const u8, into) {
                into.fill(0);
            }
            if !matches!(why, Upload::Readback) {
                let i = why as usize * 2;
                OWNED_UPLOADS[i].fetch_add(1, Ordering::Relaxed);
                OWNED_UPLOADS[i + 1].fetch_add(len, Ordering::Relaxed);
            }
        }
    }
    #[cfg(test)]
    taken_upload::pause_after_read();
    sends.seq += 1;
    shadow.newest_upload.store(sends.seq, Ordering::Relaxed);
    sends.sends.push(OwnedSend { copy: shadow.clone(), upload, offset, len, arena });
    OWNED_WAITING.store(true, Ordering::Release);
}

pub(crate) fn owned_sends_waiting() -> bool {
    OWNED_WAITING.load(Ordering::Acquire)
}

pub(crate) fn owned_sends(number: u64) -> Vec<OwnedSend> {
    let mut s = crate::diag::lock_waits::lock(
        crate::diag::lock_waits::Lock::OwnedUploads,
        &OWNED_SENDS,
    );
    OWNED_WAITING.store(false, Ordering::Release);
    let sends = std::mem::take(&mut s.sends);
    for send in &sends {
        s.staging.taken(send.arena, number);
    }
    sends
}

fn retire_buffer(shadow: Arc<Shadow>) {
    use crate::presentation::upscale::reset;
    if shadow.owned() && !shadow.pieces && reset::guarding_buffers() {
        let bytes = shadow.len.next_multiple_of(1 << 16);
        if let Err(shadow) = reset::hold(shadow, bytes) {
            crate::host::retire(shadow);
        }
    } else {
        crate::host::retire(shadow);
    }
}

pub(crate) fn unregister(resource: usize, start: u64) {
    take_entry(
        || buffers_mut(Cause::Remove),
        answers::remove,
        (start, resource),
        crate::submission::descriptor::stage::changed,
        retire_buffer,
    );
}

fn retire_unlocked() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_COPY_RETIRE_UNLOCKED")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    }) || crate::presentation::upscale::reset::guarding_buffers()
}

fn put_entry<C>(
    map: &mut BTreeMap<(u64, usize), Entry<C>>,
    key: (u64, usize),
    entry: Entry<C>,
    stale: &mut Vec<C>,
) -> Option<u64> {
    let old = map.insert(key, entry)?;
    if retire_unlocked() {
        stale.extend(old.shadow);
    }
    Some(old.end)
}

fn take_entry<'a, C: 'a>(
    lock: impl FnOnce() -> std::sync::RwLockWriteGuard<'a, BTreeMap<(u64, usize), Entry<C>>>,
    remove: impl FnOnce(&mut BTreeMap<(u64, usize), Entry<C>>, (u64, usize)) -> Option<Entry<C>>,
    key: (u64, usize),
    changed: impl FnOnce(u64, u64),
    retire: impl FnOnce(C),
) {
    let copy = {
        let mut map = lock();
        let Some(entry) = remove(&mut map, key) else { return };
        changed(key.0, entry.end);
        if !retire_unlocked() {
            return;
        }
        entry.shadow
    };
    if let Some(copy) = copy {
        retire(copy);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn extent(address: u64) -> Option<(u64, u64)> {
    buffers()
        .range(..=(address, usize::MAX))
        .rev()
        .take(64)
        .find(|(_, e)| e.end > address)
        .map(|(k, e)| (k.0, e.end - k.0))
}

#[track_caller]
pub(crate) fn find(address: u64, len: u64) -> Option<Arc<Shadow>> {
    found(address, len).map(Found::shared)
}

#[track_caller]
pub(crate) fn found(address: u64, len: u64) -> Option<Found> {
    let end = address.checked_add(len.max(1))?;
    if crate::memory::streamed::card_pieces::holds(address, len) {
        census::request(Request::Piece);
        return crate::memory::streamed::card_pieces::answer(address).map(Found::Shared);
    }
    #[cfg(feature = "diagnostics")]
    if crate::memory::pager::in_arena(address as usize, 1) {
        crate::memory::streamed::card_pieces::arena_asked(address, std::panic::Location::caller());
    }
    if let Some(copy) = kept(address, end, std::rc::Rc::clone) {
        #[cfg(feature = "diagnostics")]
        if copy.fed {
            KEPT_ASKS[0].fetch_add(1, Ordering::Relaxed);
        }
        census::request(Request::Kept);
        return Some(Found::Kept(copy));
    }
    if answers::enabled() {
        answers::discard_stale();
    } else {
        let opened = OPENED.load(Ordering::Acquire);
        KEPT_ANSWERS.with_borrow_mut(|(kept, _)| {
            if kept.iter().any(|k| k.opened != opened) {
                kept.retain(|k| k.opened == opened);
            }
        });
    }
    let mut path = Request::Read;
    let copy = lookup(address, len, end, &mut path);
    census::request(path);
    copy.map(Found::Shared)
}

pub(crate) fn held(address: u64, len: u64) -> bool {
    let Some(end) = address.checked_add(len.max(1)) else {
        return false;
    };
    crate::memory::streamed::card_pieces::holds(address, len)
        || kept(address, end, |_| ()).is_some()
        || holding(&buffers(), address, end).is_some()
}

const NULL_PAGE: u64 = 0x1_0000;

pub(crate) static NULL_ASKS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn in_null_page(address: u64) -> bool {
    address < NULL_PAGE
}

pub(crate) fn zeros() -> Option<u64> {
    zeros_made().map(|z| z.1)
}

pub(crate) fn zeros_buffer() -> Option<&'static ID3D12Resource> {
    zeros_made().map(|z| &z.0)
}

pub(crate) const ZEROS_LEN: u64 = NULL_PAGE;

fn zeros_made() -> Option<&'static (ID3D12Resource, u64)> {
    static ZEROS: std::sync::OnceLock<Option<(ID3D12Resource, u64)>> = std::sync::OnceLock::new();
    ZEROS
        .get_or_init(|| {
            let (buffer, _) = host()?.shared_buffer(crate::memory::host_pools::Pool::Copies, NULL_PAGE)?;
            crate::host::name(&buffer, || "zeros for views at a null address".into());
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            Some((buffer, gpu))
        })
        .as_ref()
}

#[cfg(feature = "diagnostics")]
fn say_null_ask(address: u64, len: u64, at: &'static std::panic::Location<'static>) {
    static SAID: Mutex<Vec<(&'static std::panic::Location<'static>, u64)>> = Mutex::new(Vec::new());
    let times = {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        match said.iter_mut().find(|s| s.0 == at) {
            Some(s) => {
                s.1 += 1;
                s.1
            }
            None => {
                said.push((at, 1));
                1
            }
        }
    };
    if !times.is_power_of_two() {
        return;
    }
    tracing::warn!(
        address = format_args!("{address:#x}"),
        len,
        times,
        asked_at = %at,
        "host copy: of title memory asked for in the first 64 KiB, or outside buffers where its window would begin there, \
         none is made"
    );
}

fn holding<C>(map: &BTreeMap<(u64, usize), Entry<C>>, address: u64, end: u64) -> Option<(u64, usize)> {
    map.range(..=(address, usize::MAX)).rev().take(64).find(|(_, e)| e.end >= end).map(|(k, _)| *k)
}

fn heap_buffer(map: &Buffers, key: (u64, usize)) -> Option<(u64, u64)> {
    let end = map.get(&key)?.end;
    if !crate::memory::regions::in_graphics_heap(key.0 as usize, end as usize) {
        return None;
    }
    map.range(..=(key.0, usize::MAX))
        .filter(|(k, e)| e.end >= end && crate::memory::regions::in_graphics_heap(k.0 as usize, e.end as usize))
        .map(|(k, e)| (k.0, e.end))
        .min_by_key(|&(start, end)| (start, std::cmp::Reverse(end)))
}

#[cfg(test)]
mod lookup_tests;

struct Holding<'a, C> {
    key: (u64, usize),
    entry: &'a Entry<C>,
    from: u64,
}

fn holding_span<C>(map: &BTreeMap<(u64, usize), Entry<C>>, address: u64, end: u64) -> Option<Holding<'_, C>> {
    let mut from = None;
    let mut passed = 0;
    for (k, e) in map.range(..=(address, usize::MAX)).rev().take(64) {
        let from = *from.get_or_insert(k.0);
        if e.end >= end {
            return Some(Holding { key: *k, entry: e, from: from.max(passed) });
        }
        passed = passed.max(e.end);
    }
    None
}

// Only cached answers need the upper bound. Keep the same read lock across
// both searches so the answer and its validity interval describe one map.
fn next_start<C>(map: &BTreeMap<(u64, usize), Entry<C>>, address: u64) -> u64 {
    use std::ops::Bound::{Excluded, Unbounded};
    map.range((Excluded((address, usize::MAX)), Unbounded))
        .next()
        .map_or(u64::MAX, |(k, _)| k.0)
}

pub(crate) fn view_extent(base: u64, width: u64, read_end: u64) -> u64 {
    if width == 0 || !width.is_multiple_of(16) {
        return width;
    }
    let Some(end) = base.checked_add(width) else { return width };
    // Trimming a view is legal only when the read fits before the padding.
    // A full-width read cannot benefit from either the cache or the map.
    // Diagnostics still need the padding and overrun counters below.
    #[cfg(not(feature = "diagnostics"))]
    if read_end >= end {
        return width;
    }
    if kept(base, end, |_| ()).is_some() {
        return width;
    }
    let map = buffers();
    let Some(entry) = padding_candidate(&map, base, end) else { return width };
    let len = entry.end - base;
    let padded = len.next_multiple_of(16) == width;
    let inside = read_end <= entry.end;
    #[cfg(feature = "diagnostics")]
    {
        let tail_held = map.range((entry.end, 0)..(end, 0)).next().is_some();
        let chain = entry.object.as_ref().map(|o| o.chain());
        drop(map);
        padded::seen(base, len, width, padded, inside, tail_held, chain);
    }
    if padded && inside { len } else { width }
}

fn padding_candidate<C>(
    map: &BTreeMap<(u64, usize), Entry<C>>,
    base: u64,
    end: u64,
) -> Option<&Entry<C>> {
    // Only a buffer starting exactly at base can supply a shorter extent.
    // Check that first, before walking up to 64 overlapping predecessors.
    let (_, entry) = map.range((base, 0)..=(base, usize::MAX)).max_by_key(|(_, e)| e.end)?;
    if entry.end >= end {
        return None;
    }
    #[cfg(not(feature = "diagnostics"))]
    if end - entry.end >= 16 {
        return None;
    }
    holding(map, base, end).is_none().then_some(entry)
}

#[cfg(feature = "diagnostics")]
mod padded {
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use crate::diag::title_writers::DEPTH;

    const CUT: usize = 0;
    const NOT_PADDED: usize = 16;
    const READ_PAST: usize = 17;
    const TAIL_HELD: usize = 18;
    const WINDOWS: usize = 19;
    const N: usize = 20;
    static COUNTS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
    static LAST: Mutex<[u64; N]> = Mutex::new([0; N]);

    #[derive(Default)]
    struct Site {
        views: u64,
        buffers: u64,
        most: u64,
    }
    type Sites = HashMap<[u64; DEPTH], Site>;
    static SITES: Mutex<Option<Sites>> = Mutex::new(None);
    static CUT_TO: Mutex<Option<HashSet<(u64, u64)>>> = Mutex::new(None);
    const BUFFERS_MOST: usize = 1 << 16;

    pub(super) fn seen(
        base: u64,
        len: u64,
        width: u64,
        padded: bool,
        inside: bool,
        tail_held: bool,
        chain: Option<[u64; DEPTH]>,
    ) {
        let add = |i: usize| COUNTS[i].fetch_add(1, Relaxed);
        if !padded {
            add(NOT_PADDED);
            return;
        }
        if !inside {
            add(READ_PAST);
            return;
        }
        let cut = width - len;
        add(CUT + cut as usize);
        if tail_held {
            add(TAIL_HELD);
        }
        let new = {
            let mut set = CUT_TO.lock().unwrap_or_else(|e| e.into_inner());
            let set = set.get_or_insert_with(HashSet::new);
            set.len() < BUFFERS_MOST && set.insert((base, len))
        };
        let mut sites = SITES.lock().unwrap_or_else(|e| e.into_inner());
        let site = sites.get_or_insert_with(HashMap::new).entry(chain.unwrap_or([0; DEPTH])).or_default();
        site.views += 1;
        site.buffers += u64::from(new);
        site.most = site.most.max(cut);
    }

    pub(super) fn window_made() {
        COUNTS[WINDOWS].fetch_add(1, Relaxed);
    }

    pub(super) fn report(frames: f64) {
        let now: [u64; N] = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
        let last = std::mem::replace(&mut *LAST.lock().unwrap_or_else(|e| e.into_inner()), now);
        let per = |i: usize| (now[i] - last[i]) as f64 / frames.max(1.0);
        let cut_now: u64 = now[CUT..CUT + 16].iter().sum();
        let cut_last: u64 = last[CUT..CUT + 16].iter().sum();
        let by_bytes: Vec<String> =
            (1..16).filter(|&b| now[CUT + b] > 0).map(|b| format!("{b} B {}", now[CUT + b])).collect();
        let sites: Vec<String> = {
            let sites = SITES.lock().unwrap_or_else(|e| e.into_inner());
            let mut rows: Vec<(&[u64; DEPTH], &Site)> = sites.iter().flatten().collect();
            rows.sort_by_key(|r| std::cmp::Reverse(r.1.views));
            rows.iter()
                .take(12)
                .map(|(chain, s)| {
                    let by = if chain.iter().all(|&f| f == 0) {
                        "a buffer of the API's".to_owned()
                    } else {
                        crate::diag::title_writers::chain_text(chain)
                    };
                    format!("{} views, {} buffers, up to {} B cut: {by}", s.views, s.buffers, s.most)
                })
                .collect()
        };
        let (alive, alive_bytes) = super::windows_in_heaps();
        tracing::debug!(
            "  buffer views whose description pads their buffer (the width rounded up to 16 B past it), per frame: \
             found by the buffer cut to its size {:.1} ({cut_now} since the start; by the bytes cut: {}); left to the \
             padded width: not the buffer's size rounded up to 16 B {:.1} ({} since the start), elements past the \
             buffer's end {:.1} ({} since the start); cut with another buffer registered in the bytes left out (must \
             be 0) {} since the start; by the creation of the buffer cut to, since the start: {}. Windows outside \
             buffers for asks in the two heaps: made {:.2} a frame ({} since the start), alive {alive} ({:.1} MB)",
            (cut_now - cut_last) as f64 / frames.max(1.0),
            if by_bytes.is_empty() { "none".to_owned() } else { by_bytes.join(", ") },
            per(NOT_PADDED),
            now[NOT_PADDED],
            per(READ_PAST),
            now[READ_PAST],
            now[TAIL_HELD],
            if sites.is_empty() { "none".to_owned() } else { sites.join("; ") },
            per(WINDOWS),
            now[WINDOWS],
            alive_bytes as f64 / 1e6,
        );
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn padded_report(frames: f64) {
    padded::report(frames);
}

#[cfg(feature = "diagnostics")]
fn windows_in_heaps() -> (u64, u64) {
    let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
    loose
        .values()
        .filter(|s| crate::memory::buffer_objects::counts_miss(s.asked[0].load(Ordering::Relaxed) as usize))
        .fold((0, 0), |(n, bytes), s| (n + 1, bytes + s.len))
}

fn counts_small(shadow: &Shadow) -> bool {
    !shadow.owned && shadow.len.next_multiple_of(1 << 16) < CARD_LEAST
}

fn note_small(shadow: &Shadow) {
    if counts_small(shadow) {
        let frame = crate::submission::frame::current();
        if shadow.seen.load(Ordering::Relaxed) != frame && shadow.seen.swap(frame, Ordering::Relaxed) != frame {
            SMALL[if shadow.card.is_some() { 1 } else { 2 }].fetch_add(1, Ordering::Relaxed);
        }
    }
}

enum Plan {
    Uploaded(Arc<crate::memory::buffer_objects::Object>),
    Owned,
    Fed(u64, u64),
    Mirrored,
}

struct Seen {
    end: u64,
    taken: bool,
    object: Option<Arc<crate::memory::buffer_objects::Object>>,
    in_class: bool,
}

impl Seen {
    fn of(entry: &Entry) -> Seen {
        Seen {
            end: entry.end,
            taken: entry.taken,
            object: entry.object.clone(),
            in_class: entry.object.as_ref().is_some_and(|o| o.in_class()),
        }
    }

    fn holds(&self, entry: &Entry) -> bool {
        entry.end == self.end
            && entry.taken == self.taken
            && match (&entry.object, &self.object) {
                (None, None) => true,
                (Some(now), Some(then)) => Arc::ptr_eq(now, then) && now.in_class() == self.in_class,
                _ => false,
            }
    }
}

#[cfg(feature = "diagnostics")]
static LOST: AtomicU64 = AtomicU64::new(0);

#[track_caller]
fn lookup(address: u64, len: u64, end: u64, path: &mut Request) -> Option<Arc<Shadow>> {
    let mut upload: Option<crate::memory::staging::Made> = None;
    'ask: loop {
        let (key, seen, plan, cause) = {
            let map = census::read(&BUFFERS, true);
            let Some(Holding { key, entry, from }) = holding_span(&map, address, end) else {
                return missed(map, address, end, len, path);
            };
            if let Some(shadow) = &entry.shadow {
                #[cfg(feature = "diagnostics")]
                if entry.object.is_none() && shadow.fed {
                    KEPT_ASKS[1].fetch_add(1, Ordering::Relaxed);
                }
                if answers::enabled() {
                    answers::remember(address, key.0, from, next_start(&map, address), entry, shadow);
                } else if entry.object.is_none() && shadow.fed {
                    keep(Kept {
                        opened: OPENED.load(Ordering::Acquire),
                        from,
                        until: next_start(&map, address),
                        end: entry.end,
                        copy: std::rc::Rc::new(shadow.clone()),
                    });
                }
                match &entry.object {
                    Some(object) if object.in_class() => return Some(shadow.clone()),
                    Some(_) if shadow.uploaded.is_some() => {}
                    _ => {
                        note_small(shadow);
                        return Some(shadow.clone());
                    }
                }
            }
            let bytes = entry.end - key.0;
            let plan = match &entry.object {
                Some(object) if object.in_class() => Plan::Uploaded(object.clone()),
                _ if crate::memory::regions::owned(key.0 as usize, bytes as usize) => Plan::Owned,
                _ if crate::memory::regions::in_graphics_heap(key.0 as usize, (key.0 + bytes) as usize)
                    && crate::memory::fed_heap::feeding(key.0, bytes) =>
                {
                    let heap = if crate::memory::fed_heap::on() && !crate::memory::fed_heap::made() { heap_buffer(&map, key) } else { None };
                    let (from, to) = heap.unwrap_or((key.0, key.0 + bytes));
                    Plan::Fed(from, to)
                }
                _ => Plan::Mirrored,
            };
            let cause = if entry.shadow.is_some() { Cause::Reclass } else { Cause::Store };
            (key, Seen::of(entry), plan, cause)
        };
        *path = Request::Create;
        let bytes = seen.end - key.0;
        let copy = match plan {
            Plan::Uploaded(object) => Arc::new(Shadow::uploaded_copy(object)?),
            Plan::Owned => Arc::new(Shadow::owned_copy(key.0, bytes, false)?),
            Plan::Fed(from, to) => match fed_for(key.0, bytes, from, to) {
                Some(fed) => fed,
                None => Arc::new(mirrored(key.0, bytes)?),
            },
            Plan::Mirrored => Arc::new(mirrored(key.0, bytes)?),
        };
        let enlisted = copy.carded().then(|| CARDED.enlist(&copy));
        let mut no_memory = false;
        loop {
            let mut map = buffers_mut(cause);
            let edit = answers::changing(&map, key, seen.end, cause);
            let entry = match holding(&map, address, end) {
                Some(k) if k == key => map.get_mut(&key).filter(|e| seen.holds(e)),
                _ => None,
            };
            let Some(entry) = entry else {
                drop(edit);
                drop(map);
                lost(copy);
                continue 'ask;
            };
            let stale = !seen.in_class && entry.shadow.as_ref().is_some_and(|s| s.uploaded.is_some());
            if !stale && let Some(shadow) = &entry.shadow {
                let shadow = shadow.clone();
                drop(edit);
                drop(map);
                lost(copy);
                note_small(&shadow);
                return Some(shadow);
            }
            let first = (copy.uploaded.is_some() && copy.direct.is_none()) || (entry.taken && entry.upload && copy.taken);
            let sends = if first && !no_memory {
                match first_sends(copy.len, &mut upload) {
                    Ok(sends) => Some(sends),
                    Err(want) => {
                        drop(edit);
                        drop(map);
                        drop(upload.take());
                        match want.make() {
                            Some(made) => upload = Some(made),
                            None => no_memory = true,
                        }
                        continue;
                    }
                }
            } else {
                None
            };
            if let Some(object) = &copy.uploaded {
                object.first_use();
            }
            if let Some(rb) = &copy.readback {
                rb.copy_made(&copy);
            }
            if first && copy.uploaded.is_none() {
                entry.upload = false;
            }
            let old = if stale { entry.shadow.take() } else { None };
            if old.is_some() {
                crate::submission::descriptor::stage::changed(key.0, entry.end);
            }
            if entry.trimmed != 0 {
                crate::memory::card_budget::trim::made_again(crate::memory::card_budget::trim::Kind::Buffer, entry.trimmed);
                (entry.trimmed, entry.back) = (0, true);
            }
            entry.shadow = Some(copy.clone());
            drop(edit);
            drop(map);
            super::census_paths::created(&copy);
            match sends {
                Some((sends, piece)) => owned_upload_held(sends, piece, &copy, Upload::First),
                None if first => no_upload(&copy),
                None => {}
            }
            if let Some(old) = old {
                retire_buffer(old);
            }
            if let Some(enlisted) = enlisted {
                enlisted.keep();
            }
            note_small(&copy);
            return Some(copy);
        }
    }
}

fn lost(copy: Arc<Shadow>) {
    #[cfg(feature = "diagnostics")]
    if !copy.fed {
        LOST.fetch_add(1, Ordering::Relaxed);
    }
    drop(copy);
}

fn fed_for(start: u64, len: u64, from: u64, to: u64) -> Option<Arc<Shadow>> {
    static MAKING: Mutex<()> = Mutex::new(());
    let making = MAKING.lock().unwrap_or_else(|e| e.into_inner());
    if !crate::memory::fed_heap::feeding(start, len) {
        return None;
    }
    if let Some(fed) = crate::memory::fed_heap::holding(start, len) {
        return Some(fed);
    }
    if crate::memory::fed_heap::made() {
        crate::memory::fed_heap::beside(start, len);
        return None;
    }
    let fed = Shadow::fed_copy(from, to - from).map(Arc::new);
    if let Some(fed) = &fed
        && crate::memory::fed_heap::fill(fed)
    {
        return Some(fed.clone());
    }
    let filled = crate::memory::fed_heap::holding(start, len);
    if filled.is_none() {
        crate::memory::fed_heap::refused(start, len, "its card buffer, or upload memory for its first fill, could not be made");
    }
    drop(making);
    drop(fed);
    filled
}

fn mirrored(start: u64, len: u64) -> Option<Shadow> {
    let size = len.next_multiple_of(1 << 16);
    let (buffer, data) = host()?.shared_buffer(crate::memory::host_pools::Pool::Copies, size)?;
    crate::host::name(&buffer, || format!("title buffer {start:#x}+{len:#x}"));
    let (buffer, card) = match card_for(size) {
        Some(on_card) => {
            crate::host::name(&on_card, || format!("title buffer {start:#x}+{len:#x} on the card"));
            tracing::debug!(start = format_args!("{start:#x}"), len, "host copy: a buffer's is in the card's memory");
            let card = Card {
                _life: Life::begin(Source::Card, size),
                hash_life: std::sync::OnceLock::new(),
                staging: buffer,
                before: Mutex::default(),
                dirty: Mutex::default(),
                sent: Mutex::default(),
                size,
            };
            (on_card, Some(card))
        }
        None => (buffer, None),
    };
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    if len >= 16 << 20 {
        tracing::debug!(start = format_args!("{start:#x}"), len, "host copy: a large buffer's made");
    } else {
        tracing::trace!(start = format_args!("{start:#x}"), len, "host copy: a buffer's made");
    }
    let mut shadow = Shadow::new(buffer, data, gpu, start, len);
    shadow._life = Life::begin(Source::Shared, size);
    if card.is_none() && size < CARD_LEAST {
        SMALL[0].fetch_add(1, Ordering::Relaxed);
    }
    shadow.card = card;
    Some(shadow)
}

#[cfg(test)]
pub(super) fn test_copy(start: u64, len: u64, shared: bool) -> Shadow {
    if shared {
        mirrored(start, len).unwrap()
    } else {
        Shadow::owned_copy(start, len, true).unwrap()
    }
}

#[track_caller]
fn missed<M: std::ops::Deref<Target = Buffers>>(
    map: M,
    address: u64,
    end: u64,
    len: u64,
    path: &mut Request,
) -> Option<Arc<Shadow>> {
    #[cfg(feature = "diagnostics")]
    let crossing = crate::memory::buffer_objects::counts_miss(address as usize).then(|| {
        map.range(..=(address, usize::MAX)).rev().take(64).any(|(k, e)| k.0 <= address && e.end > address)
    });
    drop(map);
    if address < NULL_PAGE {
        #[cfg(feature = "diagnostics")]
        say_null_ask(address, len, std::panic::Location::caller());
        NULL_ASKS.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    #[cfg(feature = "diagnostics")]
    if let Some(crossing) = crossing {
        use crate::memory::buffer_objects::Miss;
        let what = if crossing { Miss::Crossing } else { Miss::Unknown };
        crate::memory::buffer_objects::missed(address as usize, (end - address) as usize, std::panic::Location::caller(), what);
    }
    loose(address, end, len <= 1, path)
}

const WINDOW: u64 = 4 << 20;

fn window_of(address: u64, end: u64, grid: u64) -> (u64, u64) {
    let start = address & !(grid - 1);
    (start, end.next_multiple_of(grid) - start)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn window_cover() -> u64 {
    let loose = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
    cover(loose.keys().copied())
}

#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
fn cover(windows: impl Iterator<Item = (u64, u64)>) -> u64 {
    let (mut covered, mut reached) = (0, 0);
    for (start, bytes) in windows {
        let end = start + bytes;
        if end > reached {
            covered += end - start.max(reached);
            reached = end;
        }
    }
    covered
}

static LOOSE: Mutex<BTreeMap<(u64, u64), Arc<Shadow>>> = Mutex::new(BTreeMap::new());

#[track_caller]
fn loose(address: u64, end: u64, unsized_ask: bool, path: &mut Request) -> Option<Arc<Shadow>> {
    let mut map = LOOSE.lock().unwrap_or_else(|e| e.into_inner());
    let (start, len) = window_of(address, end, WINDOW);
    if start < NULL_PAGE {
        drop(map);
        #[cfg(feature = "diagnostics")]
        say_null_ask(address, end - address, std::panic::Location::caller());
        NULL_ASKS.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let note = |shadow: &Shadow| {
        crate::host::note_used(&shadow.used);
        shadow.asked[0].fetch_min(address, Ordering::Relaxed);
        shadow.asked[1].fetch_max(end, Ordering::Relaxed);
        if unsized_ask {
            shadow.unsized_asks.fetch_add(1, Ordering::Relaxed);
        }
    };
    if let Some(shadow) = map.get(&(start, len)) {
        note(shadow);
        return Some(shadow.clone());
    }
    *path = Request::Create;
    if crate::memory::regions::owned(start as usize, len as usize) {
        crate::memory::regions::refused(crate::memory::regions::Refused::Window, address as usize, (end - address) as usize);
        let shadow = Arc::new(Shadow::owned_copy(start, len, true)?);
        super::census_paths::created(&shadow);
        note(&shadow);
        map.insert((start, len), shadow.clone());
        crate::submission::descriptor::stage::changed(start, start + len);
        return Some(shadow);
    }
    if crate::memory::regions::touches_taken(start as usize, len as usize) {
        crate::memory::regions::window_over_taken(
            address as usize,
            (end - address) as usize,
            start as usize,
            len as usize,
            std::panic::Location::caller(),
        );
    }
    let host = host()?;
    let _ = crate::memory::card_budget::may_place(len);
    let (buffer, data) = host.shared_buffer(crate::memory::host_pools::Pool::Copies, len)?;
    crate::host::name(&buffer, || format!("title memory {start:#x}+{len:#x}"));
    let gpu = unsafe { buffer.GetGPUVirtualAddress() };
    tracing::trace!(
        start = format_args!("{start:#x}"),
        len,
        "host copy: of loose memory, made"
    );
    #[cfg(feature = "diagnostics")]
    if crate::memory::buffer_objects::counts_miss(address as usize) {
        padded::window_made();
    }
    let mut shadow = Shadow::new(buffer, data, gpu, start, len);
    shadow._life = Life::begin(Source::Shared, len);
    shadow.window = true;
    let shadow = Arc::new(shadow);
    super::census_paths::created(&shadow);
    note(&shadow);
    map.insert((start, len), shadow.clone());
    crate::submission::descriptor::stage::changed(start, start + len);
    Some(shadow)
}

pub(crate) fn near(va: u64) -> String {
    let mut all: Vec<(u64, u64, u64)> = buffers()
        .values()
        .filter_map(|e| e.shadow.as_deref().map(|s| (s.gpu, s.start, s.len)))
        .collect();
    all.extend(
        LOOSE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|s| (s.gpu, s.start, s.len)),
    );
    let below = all.iter().filter(|c| c.0 <= va).max();
    let above = all.iter().filter(|c| c.0 > va).min();
    let mut text = match below {
        Some(&(gpu, start, len)) => format!(
            "; the nearest title memory copy below it: {start:#x}+{len:#x} at host {gpu:#x}, offset {:#x}",
            va - gpu
        ),
        None => "; no title memory copy below it".into(),
    };
    if let Some(&(gpu, start, len)) = above {
        text.push_str(&format!(
            "; the nearest above: {start:#x}+{len:#x} at host {gpu:#x} ({} copies in all)",
            all.len()
        ));
    }
    text
}
