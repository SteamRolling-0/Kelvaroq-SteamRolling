// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![cfg_attr(not(feature = "diagnostics"), allow(dead_code))]

use std::collections::BTreeMap;
use std::sync::RwLock;

use kept_ranges::KeptRanges;

mod kept_ranges;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy)]
enum Count {
    Refreshes,
    Asked,
    RefreshUs,
    Reads,
    Read,
    AllReads,
    AllRead,
    Compares,
    Compared,
    WrittenBack,
    AskUs,
    Why,
    Kept = 16,
    KeptBytes,
    Unbacked,
    UnbackedBytes,
    OnCard,
    OnCardBytes,
    Into,
}

const COUNTS: usize = 23;

#[derive(Clone, Copy)]
pub(crate) enum Why {
    First,
    Written,
    Unwatched,
    BySize,
    Final,
}

const WHYS: usize = 5;
const WHY_WORDS: [&str; WHYS] =
    ["never copied before", "said written", "not watched", "a root view by size", "a final range's one copy"];

struct Region {
    base: usize,
    len: usize,
    kind: u32,
    flags: u64,
    protect: u32,
    counts: [AtomicU64; COUNTS],
}

static REGIONS: RwLock<Vec<Region>> = RwLock::new(Vec::new());
static OUTSIDE: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

const POOL: (u32, u64, u32) = (0x2040_2000, 0x23, 0x2404);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Pool,
    Taken,
}

static OWNED: RwLock<BTreeMap<usize, (usize, Owner)>> = RwLock::new(BTreeMap::new());
static ANY_OWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ANY_TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TAKEN_NOW: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static TAKEN_FRAME: std::sync::Mutex<BTreeMap<usize, u64>> = std::sync::Mutex::new(BTreeMap::new());

fn taken_met(at: usize, len: usize) -> String {
    let end = at.saturating_add(len.max(1));
    let owned = owned_map();
    let frames = TAKEN_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let mut met: Vec<String> = meeting(&owned, at, end)
        .filter(|r| r.2 == Owner::Taken)
        .map(|r| match frames.get(&r.0) {
            Some(frame) => format!("{:#x}+{:#x} taken in frame {frame}", r.0, r.1 - r.0),
            None => format!("{:#x}+{:#x}", r.0, r.1 - r.0),
        })
        .collect();
    met.reverse();
    met.join(", ")
}

const SAID_EACH: u64 = 16;

fn owned_map() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, (usize, Owner)>> {
    OWNED.read().unwrap_or_else(|e| e.into_inner())
}

fn meeting(map: &BTreeMap<usize, (usize, Owner)>, at: usize, end: usize) -> impl Iterator<Item = (usize, usize, Owner)> + '_ {
    map.range(..end).rev().take_while(move |(_, v)| v.0 > at).map(|(&s, &(e, o))| (s, e, o))
}

const WC_HEAP: (u32, u64, u32) = (0x2000_3000, 0x283, 0x2404);

static WC_HEAPS: KeptRanges = KeptRanges::new();

pub(crate) fn in_wc_heap(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    WC_HEAPS.any_where(|base, n| base <= at && end <= base + n)
}

pub(crate) fn meets_wc_heap(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    WC_HEAPS.any_where(|base, n| base < end && at < base + n)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn wc_heap_parts(from: usize, to: usize) -> Vec<(usize, usize)> {
    if !WC_HEAPS.any() || from >= to {
        return Vec::new();
    }
    let mut parts: Vec<(usize, usize)> = WC_HEAPS
        .read()
        .iter()
        .filter(|&&(base, n)| base < to && from < base + n)
        .map(|&(base, n)| (from.max(base), to.min(base + n)))
        .collect();
    parts.sort_unstable();
    parts
}

pub(crate) fn is_wc_heap(kind: u32, flags: u64, protect: u32) -> bool {
    (kind, flags, protect) == WC_HEAP
}

fn wc_heap(base: usize, len: usize, kind: u32, flags: u64, protect: u32) {
    if (kind, flags, protect) != WC_HEAP {
        return;
    }
    if !WC_HEAPS.add(base, len) {
        return;
    }
    tracing::debug!(
        base = format_args!("{base:#x}"),
        len = format_args!("{len:#x}"),
        "write-combined heap: its reservation (its buffers' final ranges)"
    );
}

const GPU_COHERENT: u32 = 0x2_0000;

static COHERENT: KeptRanges = KeptRanges::new();

pub(crate) fn in_coherent(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    COHERENT.any_where(|base, n| base <= at && end <= base + n)
}

fn coherent(base: usize, len: usize, protect: u32) {
    if protect & GPU_COHERENT == 0 {
        return;
    }
    COHERENT.add(base, len);
}

static COMMITTED: KeptRanges = KeptRanges::new();

pub(crate) fn in_committed_heap(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    COMMITTED.any_where(|base, n| base <= at && end <= base + n)
}

fn committed_heap(base: usize, len: usize, kind: u32, flags: u64, protect: u32) {
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_READWRITE: u32 = 4;
    let heap = (kind, flags, protect) == WC_HEAP || protect & GPU_COHERENT != 0;
    if !heap || kind & MEM_COMMIT == 0 || protect & 0xff != PAGE_READWRITE {
        return;
    }
    COMMITTED.add(base, len);
}

pub(crate) fn owned(at: usize, len: usize) -> bool {
    if !ANY_OWNED.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    owned_map().range(..=at).next_back().is_some_and(|(_, v)| end <= v.0)
}

pub(crate) fn touches_owned(at: usize, len: usize) -> bool {
    if !ANY_OWNED.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    meeting(&owned_map(), at, end).next().is_some()
}

#[inline]
pub(crate) fn touches_taken(at: usize, len: usize) -> bool {
    if !ANY_TAKEN.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    meeting(&owned_map(), at, end).any(|r| r.2 == Owner::Taken)
}

pub(crate) fn in_taken(at: usize, len: usize) -> bool {
    if !ANY_TAKEN.load(Relaxed) {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    owned_map().range(..=at).next_back().is_some_and(|(_, v)| end <= v.0 && v.1 == Owner::Taken)
}

pub(crate) fn taken_meeting(at: usize, len: usize) -> Vec<usize> {
    if !ANY_TAKEN.load(Relaxed) {
        return Vec::new();
    }
    let end = at.saturating_add(len.max(1));
    meeting(&owned_map(), at, end).filter(|r| r.2 == Owner::Taken).map(|r| r.0).collect()
}

pub(crate) fn take(start: usize, len: usize) -> bool {
    let Some(end) = start.checked_add(len).filter(|_| len > 0) else { return false };
    let mut owned = OWNED.write().unwrap_or_else(|e| e.into_inner());
    if meeting(&owned, start, end).next().is_some() {
        return false;
    }
    owned.insert(start, (end, Owner::Taken));
    TAKEN_FRAME.lock().unwrap_or_else(|e| e.into_inner()).insert(start, crate::submission::frame::current());
    ANY_OWNED.store(true, Relaxed);
    ANY_TAKEN.store(true, Relaxed);
    TAKEN_NOW[0].fetch_add(1, Relaxed);
    TAKEN_NOW[1].fetch_add(len as u64, Relaxed);
    true
}

pub(crate) fn untake(start: usize) -> bool {
    let mut owned = OWNED.write().unwrap_or_else(|e| e.into_inner());
    let Some(&(end, Owner::Taken)) = owned.get(&start) else { return false };
    owned.remove(&start);
    TAKEN_FRAME.lock().unwrap_or_else(|e| e.into_inner()).remove(&start);
    TAKEN_NOW[0].fetch_sub(1, Relaxed);
    TAKEN_NOW[1].fetch_sub((end - start) as u64, Relaxed);
    ANY_OWNED.store(!owned.is_empty(), Relaxed);
    true
}

pub(crate) fn taken_now() -> [u64; 2] {
    std::array::from_fn(|i| TAKEN_NOW[i].load(Relaxed))
}

pub(crate) fn reservations() -> Vec<(usize, usize)> {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    regions.iter().map(|r| (r.base, r.len)).collect()
}

pub(crate) fn pool_ranges() -> Vec<(usize, usize)> {
    owned_map().iter().filter(|(_, v)| v.1 == Owner::Pool).map(|(&s, v)| (s, v.0)).collect()
}

static POOL_PLACEMENTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn pool_placements() -> u64 {
    POOL_PLACEMENTS.load(Relaxed)
}

pub(crate) fn pool_range_of(address: usize) -> Option<(usize, usize)> {
    owned_map().range(..=address).next_back().filter(|(_, v)| v.1 == Owner::Pool && address < v.0).map(|(&s, v)| (s, v.0))
}

pub(crate) fn pool_pages(from: usize, to: usize) -> Option<Vec<(usize, [usize; 2])>> {
    let mut pages = Vec::new();
    MAPPED_PAGES.get()?(from, to, &mut pages).then_some(pages)
}

pub type MappedPages = fn(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool;

static MAPPED_PAGES: std::sync::OnceLock<MappedPages> = std::sync::OnceLock::new();

pub fn mapped_pages_from(pages: MappedPages) {
    let _ = MAPPED_PAGES.set(pages);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn log_pool(textures: &[(usize, usize, u64)], all: &[(usize, usize, u64, usize)]) {
    const PAGE: usize = 64 << 10;
    let mib = |v: u64| v as f64 / (1 << 20) as f64;
    let pool = pool_ranges();
    if pool.is_empty() {
        tracing::debug!("memory of the alias pool: no reservation of it alive");
        return;
    }
    let reserved: usize = pool.iter().map(|&(s, e)| e - s).sum();
    fn under(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
        ranges.sort_unstable();
        let mut high = 0;
        for range in &mut ranges {
            high = high.max(range.1);
            range.1 = high;
        }
        ranges
    }
    fn lies(ranges: &[(usize, usize)], at: usize) -> bool {
        let i = ranges.partition_point(|&(s, _)| s < at + PAGE);
        i > 0 && ranges[i - 1].1 > at
    }
    let mut buffers = [0u64; 4];
    let mut buffer_ranges = Vec::new();
    static DUMP: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("KELVAROQ_ALIAS_POOL_DUMP").is_some_and(|v| v == "1"));
    let mut window_ranges = Vec::new();
    for &(from, to) in &pool {
        for (start, len, window) in crate::memory::shadow::owned_in(from as u64, to as u64) {
            let i = if window { 2 } else { 0 };
            buffers[i] += 1;
            buffers[i + 1] += len.next_multiple_of(PAGE as u64);
            let range = (start as usize, (start + len) as usize);
            if window { window_ranges.push(range) } else { buffer_ranges.push(range) }
        }
    }
    let buffer_raw = buffer_ranges.clone();
    let buffer_ranges = under(buffer_ranges);
    let window_ranges = under(window_ranges);
    let texture_ranges = under(textures.iter().map(|&(s, e, _)| (s, e)).collect());
    let texture_host: u64 = textures.iter().map(|t| t.2).sum();
    let texture_title: u64 = textures.iter().map(|t| (t.1 - t.0) as u64).sum();
    let pages = match MAPPED_PAGES.get() {
        None => "physical pages not known: kelvaroq_hle gave no way to ask".to_owned(),
        Some(ask) => {
            let mut mapped = Vec::new();
            let known = pool.iter().all(|&(from, to)| ask(from, to, &mut mapped));
            if known && *DUMP {
                let mut names: Vec<[usize; 2]> = mapped.iter().map(|m| m.1).collect();
                names.sort_unstable();
                names.dedup();
                let number: std::collections::HashMap<[usize; 2], usize> = names.iter().enumerate().map(|(i, &n)| (n, i)).collect();
                let by_address: std::collections::BTreeMap<usize, usize> = mapped.iter().map(|&(at, page)| (at, number[&page])).collect();
                let line = |kind: &str, start: usize, end: usize, host: u64| {
                    let mut runs = String::new();
                    let mut run: Option<(usize, usize)> = None;
                    let close = |run: (usize, usize), runs: &mut String| {
                        if !runs.is_empty() {
                            runs.push(',');
                        }
                        if run.0 == run.1 { runs.push_str(&run.0.to_string()) } else { runs.push_str(&format!("{}-{}", run.0, run.1)) }
                    };
                    for (_, &page) in by_address.range(start & !(PAGE - 1)..end) {
                        run = match run {
                            Some((a, b)) if page == b + 1 => Some((a, page)),
                            Some(r) => {
                                close(r, &mut runs);
                                Some((page, page))
                            }
                            None => Some((page, page)),
                        };
                    }
                    if let Some(r) = run {
                        close(r, &mut runs);
                    }
                    tracing::debug!("alias pool dump: {kind} at {start:#x} title bytes {} host bytes {host} pages {runs}", end - start);
                };
                tracing::debug!("alias pool dump: begins, {} physical pages, {} textures, {} buffers", names.len(), all.len(), buffer_raw.len());
                for &(start, end, host, kind) in all {
                    line(crate::textures::resource::KINDS[kind], start, end, host);
                }
                for &(start, end) in &buffer_raw {
                    line("buffer", start, end, ((end - start) as u64).next_multiple_of(PAGE as u64));
                }
                tracing::debug!("alias pool dump: ends");
            }
            let mut by_address = [0u64; 4];
            let mut physical: std::collections::HashMap<[usize; 2], (u64, u8)> =
                std::collections::HashMap::with_capacity(mapped.len());
            for &(at, page) in &mapped {
                let kinds = u8::from(lies(&buffer_ranges, at))
                    | u8::from(lies(&texture_ranges, at)) << 1
                    | u8::from(lies(&window_ranges, at)) << 2;
                for (bit, n) in by_address.iter_mut().take(3).enumerate() {
                    *n += u64::from(kinds >> bit & 1);
                }
                by_address[3] += u64::from(kinds == 0);
                let entry = physical.entry(page).or_default();
                entry.0 += 1;
                entry.1 |= kinds;
            }
            let shared: u64 = physical.values().filter(|p| p.0 > 1).map(|p| p.0).sum();
            let most = physical.values().map(|p| p.0).max().unwrap_or(0);
            let mut distinct = [0u64; 5];
            for &(_, kinds) in physical.values() {
                distinct[0] += u64::from(kinds & 1 != 0);
                distinct[1] += u64::from(kinds & 2 != 0);
                distinct[2] += u64::from(kinds & 3 != 0);
                distinct[3] += u64::from(kinds & 4 != 0);
                distinct[4] += u64::from(kinds == 0);
            }
            let page_mib = |n: u64| mib(n * PAGE as u64);
            let [b, t, e, w, none] = distinct;
            if !known {
                "physical pages not known this time: a mapping call held their table".to_owned()
            } else {
                format!(
                    "address pages mapped {} ({:.1} MiB) of {}; distinct physical pages under them {} ({:.1} MiB); \
                     address pages whose physical page another address page of the pool shows too {}, the most address \
                     pages one physical page shows at {most}; distinct physical pages any of whose address pages lies \
                     under a buffer's host copy {b} ({:.1} MiB), a texture's {t} ({:.1} MiB), either {e} ({:.1} MiB), a \
                     window's {w} ({:.1} MiB), none of these at any address {none} ({:.1} MiB); address pages under a \
                     buffer's host copy {}, a texture's {}, a window's {}, none {}",
                    mapped.len(),
                    page_mib(mapped.len() as u64),
                    reserved / PAGE,
                    physical.len(),
                    page_mib(physical.len() as u64),
                    shared,
                    page_mib(b),
                    page_mib(t),
                    page_mib(e),
                    page_mib(w),
                    page_mib(none),
                    by_address[0],
                    by_address[1],
                    by_address[2],
                    by_address[3],
                )
            }
        }
    };
    tracing::debug!(
        "memory of the alias pool: reserved {} ({:.1} MiB); host copies of buffers in it {} {:.1} MiB, of windows \
         outside buffers {} {:.1} MiB, of textures {} {:.1} MiB ({:.1} MiB of title memory); {pages}",
        pool.iter().map(|&(s, e)| format!("{s:#x}+{:#x}", e - s)).collect::<Vec<_>>().join(", "),
        mib(reserved as u64),
        buffers[0],
        mib(buffers[1]),
        buffers[2],
        mib(buffers[3]),
        textures.len(),
        mib(texture_host),
        mib(texture_title),
    );
}

fn own(base: usize, len: usize, kind: u32, flags: u64, protect: u32, title_placed: bool) {
    if title_placed && (kind, flags, protect) != POOL {
        return;
    }
    let mut owned = OWNED.write().unwrap_or_else(|e| e.into_inner());
    let end = base + len;
    if (kind, flags, protect) == POOL {
        POOL_PLACEMENTS.fetch_add(1, Relaxed);
        let held = owned.range(..=base).next_back().is_some_and(|(_, v)| end <= v.0);
        if !held {
            let gone: Vec<(usize, usize)> =
                owned.iter().filter(|(_, v)| v.1 == Owner::Pool).map(|(&b, v)| (b, v.0)).collect();
            for (b, e) in gone {
                owned.remove(&b);
                tracing::debug!(
                    base = format_args!("{b:#x}"),
                    len = format_args!("{:#x}", e - b),
                    "alias pool: a reservation of it was given back: the title reserved its next pool"
                );
            }
            owned.insert(base, (end, Owner::Pool));
            tracing::debug!(
                base = format_args!("{base:#x}"),
                len = format_args!("{len:#x}"),
                "alias pool: its reservation (its memory is the GPU's)"
            );
        }
    } else {
        let cut: Vec<(usize, usize)> =
            meeting(&owned, base, end).filter(|r| r.2 == Owner::Pool).map(|r| (r.0, r.1)).collect();
        for (b, e) in cut {
            tracing::debug!(
                base = format_args!("{b:#x}"),
                len = format_args!("{:#x}", e - b),
                by = format_args!("{base:#x}+{len:#x}"),
                "alias pool: a reservation of it was given back: another reservation lies over it"
            );
            owned.remove(&b);
            if b < base {
                owned.insert(b, (base, Owner::Pool));
            }
            if end < e {
                owned.insert(end, (e, Owner::Pool));
            }
        }
    }
    ANY_OWNED.store(!owned.is_empty(), Relaxed);
}

pub fn reserved(base: usize, len: usize, kind: u32, flags: u64, protect: u32, title_placed: bool) {
    if len == 0 {
        return;
    }
    RESERVED.fetch_add(1, Relaxed);
    own(base, len, kind, flags, protect, title_placed);
    wc_heap(base, len, kind, flags, protect);
    coherent(base, len, protect);
    committed_heap(base, len, kind, flags, protect);
    let mut regions = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    super::census_paths::reservation();
    if let Some(r) = regions.iter_mut().find(|r| r.base == base && r.len == len) {
        (r.kind, r.flags, r.protect) = (kind, flags, protect);
        return;
    }
    regions.push(Region {
        base,
        len,
        kind,
        flags,
        protect,
        counts: [const { AtomicU64::new(0) }; COUNTS],
    });
}

fn smallest(regions: &[Region], at: usize) -> Option<&Region> {
    regions.iter().filter(|r| r.base <= at && at - r.base < r.len).min_by_key(|r| r.len)
}

fn counters(regions: &[Region], at: usize) -> (&[AtomicU64; COUNTS], usize) {
    let border = regions
        .iter()
        .flat_map(|r| [r.base, r.base + r.len])
        .filter(|&b| b > at)
        .min()
        .unwrap_or(usize::MAX);
    (smallest(regions, at).map_or(&OUTSIDE, |r| &r.counts), border)
}

fn count(from: usize, to: usize, event: Count, bytes: Count) {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut at = from;
    while at < to {
        let (c, border) = counters(&regions, at);
        if at == from {
            c[event as usize].fetch_add(1, Relaxed);
        }
        let upto = border.min(to);
        c[bytes as usize].fetch_add((upto - at) as u64, Relaxed);
        at = upto;
    }
}

const GPU_EXECUTE_READ: u32 = 0x8000;

pub(crate) fn in_execute_read(at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let Some(holder) = smallest(&regions, at) else {
        return false;
    };
    holder.protect & GPU_EXECUTE_READ != 0
        && end <= holder.base + holder.len
        && !regions.iter().any(|r| r.base > at && r.base < end && r.len < holder.len)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn base_of(address: usize) -> usize {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    regions
        .iter()
        .filter(|r| r.base <= address && address - r.base < r.len)
        .min_by_key(|r| r.len)
        .map_or(0, |r| r.base)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn describe(base: usize) -> String {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let Some(r) = regions.iter().filter(|r| r.base == base).min_by_key(|r| r.len) else {
        return "memory in no reservation".to_owned();
    };
    let class = if in_wc_heap(r.base, r.len) {
        "the write-combined heap".to_owned()
    } else if owned(r.base, r.len) {
        "the alias pool".to_owned()
    } else {
        format!("flags {:#x}, protection {:#x}: {}", r.flags, r.protect, words(r.flags, r.protect))
    };
    format!("reservation {:#x}+{:#x} ({class})", r.base, r.len)
}

pub(crate) fn refreshed(from: usize, len: usize, us: u64) {
    count(from, from + len, Count::Refreshes, Count::Asked);
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    counters(&regions, from).0[Count::RefreshUs as usize].fetch_add(us, Relaxed);
}

pub(crate) fn read(from: usize, to: usize) {
    count(from, to, Count::Reads, Count::Read);
}

pub(crate) fn why(from: usize, to: usize, why: Why) {
    #[cfg(feature = "diagnostics")]
    crate::memory::finals::reading(match why {
        Why::First | Why::Written | Why::Unwatched => crate::memory::finals::Reader::Refresh,
        Why::BySize => crate::memory::finals::Reader::BySize,
        Why::Final => crate::memory::finals::Reader::Once,
    });
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut at = from;
    while at < to {
        let (c, border) = counters(&regions, at);
        let upto = border.min(to);
        c[Count::Why as usize + why as usize].fetch_add((upto - at) as u64, Relaxed);
        at = upto;
    }
}

pub(crate) fn asked(from: usize, us: u64) {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    counters(&regions, from).0[Count::AskUs as usize].fetch_add(us, Relaxed);
}

static RESERVED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn told() -> u64 {
    RESERVED.load(Relaxed)
}

pub(crate) fn with_flags(flags: u64) -> Vec<(usize, usize)> {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    regions.iter().filter(|r| r.flags == flags).map(|r| (r.base, r.len)).collect()
}

const GRAPHICS_HEAP: u64 = 0x27;

pub(crate) fn in_graphics_heap(at: usize, end: usize) -> bool {
    let mut regions = with_flags(GRAPHICS_HEAP);
    regions.sort_unstable();
    let mut reached = at;
    for (base, len) in regions {
        if base <= reached && base + len > reached {
            reached = base + len;
        }
    }
    reached >= end
}

pub(crate) fn graphics_heap() -> Vec<(u64, u64)> {
    let mut regions = with_flags(GRAPHICS_HEAP);
    regions.sort_unstable();
    let mut runs: Vec<(u64, u64)> = Vec::new();
    for (base, len) in regions {
        let (start, end) = (base as u64, (base + len) as u64);
        match runs.last_mut() {
            Some(run) if start <= run.1 => run.1 = run.1.max(end),
            _ => runs.push((start, end)),
        }
    }
    runs
}

pub(crate) fn read_any(from: usize, len: usize) {
    count(from, from + len, Count::AllReads, Count::AllRead);
    #[cfg(feature = "diagnostics")]
    crate::memory::finals::read(from, len);
}

pub(crate) fn compared(from: usize, len: usize, written: usize) {
    count(from, from + len, Count::Compares, Count::Compared);
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    counters(&regions, from).0[Count::WrittenBack as usize].fetch_add(written as u64, Relaxed);
}

pub(crate) fn kept(from: usize, len: usize) {
    count(from, from + len, Count::Kept, Count::KeptBytes);
}

pub(crate) fn unbacked(from: usize, len: usize) {
    count(from, from + len, Count::Unbacked, Count::UnbackedBytes);
}

pub(crate) fn on_card(dst: usize, src: usize, len: usize) {
    let at = if owned(dst, len) { dst } else { src };
    count(at, at + len, Count::OnCard, Count::OnCardBytes);
}

pub(crate) fn into(to: usize, len: usize) {
    if !touches_owned(to, len) {
        return;
    }
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut at = to;
    while at < to + len {
        let (c, border) = counters(&regions, at);
        let upto = border.min(to + len);
        if owned(at, 1) {
            c[Count::Into as usize].fetch_add((upto - at) as u64, Relaxed);
        }
        at = upto;
    }
}

pub(crate) static REFUSED: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

const REFUSED_WORDS: [&str; 9] = [
    "rectangle lists whose vertices lie in it not drawn",
    "read backs into it not made (a pitch or offset the host cannot copy to)",
    "bottom-of-pipe writes into it made in title memory only",
    "constants in it read from title memory (no room on the card for the list)",
    "title copies over it not made (no host copy)",
    "windows of title memory outside buffers made in it",
    "windows of title memory made partly over a taken buffer (mirrored: their bytes there are title memory's)",
    "windows of title memory already over a buffer when it was taken (mirrored as before)",
    "title copies partly over it made in title memory (a side neither wholly the GPU's nor wholly not)",
];

#[derive(Clone, Copy)]
pub(crate) enum Refused {
    Rects,
    ReadBack,
    Write,
    Constants,
    Copy,
    Window,
    WindowPart,
    WindowBefore,
    CopyPart,
}

pub(crate) fn refused(kind: Refused, at: usize, len: usize) {
    if REFUSED[kind as usize].fetch_add(1, Relaxed) == 0 {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            len,
            "memory the GPU owns: {} (said once; diagnostics builds count them with the reservations)",
            REFUSED_WORDS[kind as usize]
        );
    }
}

#[cold]
pub(crate) fn window_over_taken(at: usize, len: usize, start: usize, bytes: usize, asker: &'static std::panic::Location<'static>) {
    let nth = REFUSED[Refused::WindowPart as usize].fetch_add(1, Relaxed) + 1;
    let Some(level) = window_over_taken_said(nth) else { return };
    let frame = crate::submission::frame::current();
    let buffers = taken_met(start, bytes);
    macro_rules! say {
        ($level:ident) => {
            tracing::$level!(
                at = format_args!("{at:#x}"),
                len,
                window = format_args!("{start:#x}+{bytes:#x}"),
                asker = %asker,
                nth,
                frame,
                buffers = %buffers,
                "memory the GPU owns: a window of title memory outside buffers is made partly over a buffer the \
                 GPU owns: it shows title memory's bytes there, not what the GPU holds (said once; the next 16 \
                 and each that doubles the count at debug level)"
            )
        };
    }
    if level == tracing::Level::WARN {
        say!(warn);
    } else {
        say!(debug);
    }
}

fn window_over_taken_said(nth: u64) -> Option<tracing::Level> {
    match nth {
        1 => Some(tracing::Level::WARN),
        n if n <= SAID_EACH + 1 || n.is_power_of_two() => Some(tracing::Level::DEBUG),
        _ => None,
    }
}

pub(crate) static STALE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

static STALE_AT: std::sync::Mutex<Vec<(&'static std::panic::Location<'static>, u64, u64)>> =
    std::sync::Mutex::new(Vec::new());

#[cold]
pub(crate) fn stale_read(at: usize, len: usize, from: &'static std::panic::Location<'static>) {
    STALE[0].fetch_add(1, Relaxed);
    STALE[1].fetch_add(len as u64, Relaxed);
    STALE[2].fetch_add(1, Relaxed);
    STALE[3].fetch_add(len as u64, Relaxed);
    let nth = {
        let mut by = STALE_AT.lock().unwrap_or_else(|e| e.into_inner());
        match by.iter_mut().find(|e| std::ptr::eq(e.0, from)) {
            Some(e) => {
                e.1 += 1;
                e.2 += len as u64;
                e.1
            }
            None => {
                by.push((from, 1, len as u64));
                1
            }
        }
    };
    if nth <= SAID_EACH || nth.is_power_of_two() {
        tracing::error!(
            at = format_args!("{at:#x}"),
            len,
            reader = %from,
            nth,
            frame = crate::submission::frame::current(),
            buffers = %taken_met(at, len),
            "title memory read inside a buffer the GPU owns: the bytes there are not what the GPU holds \
             (a reader's first 16 said, then each that doubles its count)"
        );
    }
}

pub(crate) fn stale_readers() -> Vec<(String, u64, u64)> {
    let by = STALE_AT.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<(String, u64, u64)> = by.iter().map(|e| (e.0.to_string(), e.1, e.2)).collect();
    out.sort_by(|a, b| b.2.cmp(&a.2));
    out
}

fn words(flags: u64, protect: u32) -> String {
    let mut w = Vec::new();
    w.push(match flags & 3 {
        1 => "reached by the CPU only",
        2 => "reached by the GPU only",
        3 => "reached by both",
        _ => "reached by neither",
    });
    w.push(match protect & 0xff {
        1 => "CPU no access",
        2 => "CPU read-only",
        4 => "CPU read-write",
        _ => "CPU other",
    });
    for (bit, word) in [
        (0x400, "write-combined"),
        (0x800, "GPU no access"),
        (0x1000, "GPU read-only"),
        (0x2000, "GPU read-write"),
        (0x4000, "GPU execute"),
        (0x8000, "GPU execute-read"),
        (0x1_0000, "GPU execute-read-write"),
        (0x2_0000, "GPU coherent"),
        (0x4_0000, "GPU uncached"),
    ] {
        if protect & bit != 0 {
            w.push(word);
        }
    }
    w.join(", ")
}

pub(crate) fn log(frames: f64) {
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    static TABLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    if TABLE.swap(regions.len(), Relaxed) != regions.len() {
        tracing::debug!("  the title's reservations: {} (an address belongs to the smallest that holds it)", regions.len());
        let mut all: Vec<&Region> = regions.iter().collect();
        all.sort_by_key(|r| (r.base, std::cmp::Reverse(r.len)));
        for r in all {
            tracing::debug!(
                "  reservation {:#x}+{:#x} ({:.1} MB): allocation type {:#x}, XMem flags {:#x}, protection {:#x} ({})",
                r.base,
                r.len,
                r.len as f64 / 1e6,
                r.kind,
                r.flags,
                r.protect,
                words(r.flags, r.protect),
            );
        }
    }
    let take = |c: &[AtomicU64; COUNTS]| -> [f64; COUNTS] { std::array::from_fn(|i| c[i].swap(0, Relaxed) as f64 / frames) };
    let mut rows: Vec<(String, [f64; COUNTS])> = regions
        .iter()
        .map(|r| {
            (
                format!("{:#x}+{:#x} (flags {:#x}, protection {:#x}: {})", r.base, r.len, r.flags, r.protect, words(r.flags, r.protect)),
                take(&r.counts),
            )
        })
        .collect();
    rows.push(("none (memory in no reservation)".to_string(), take(&OUTSIDE)));
    rows.retain(|(_, c)| c.iter().any(|&v| v > 0.0));
    rows.sort_by(|a, b| b.1[Count::AllRead as usize].total_cmp(&a.1[Count::AllRead as usize]));
    let sum = |i: Count| rows.iter().map(|(_, c)| c[i as usize]).sum::<f64>();
    tracing::debug!(
        "  title memory by the title's reservations, per frame: {:.0} refreshes of buffers' host copies asked about {:.1} MB \
         in {:.1} ms; {:.1} MB read into those copies in {:.0} reads; {:.1} MB read for any purpose in {:.0} reads; {:.1} MB \
         compared after submissions in {:.0} ranges, {:.2} MB of it written back (bytes are split at the reservations' \
         borders; a refresh's time and a range's written-back bytes go where it starts)",
        sum(Count::Refreshes),
        sum(Count::Asked) / 1e6,
        sum(Count::RefreshUs) / 1e3,
        sum(Count::Read) / 1e6,
        sum(Count::Reads),
        sum(Count::AllRead) / 1e6,
        sum(Count::AllReads),
        sum(Count::Compared) / 1e6,
        sum(Count::Compares),
        sum(Count::WrittenBack) / 1e6,
    );
    for (name, c) in rows {
        let v = |i: Count| c[i as usize];
        tracing::debug!(
            "  by reservation {name}: {:.0} refreshes asked about {:.1} MB in {:.1} ms; {:.2} MB read into copies in {:.0} \
             reads; {:.2} MB read for any purpose in {:.0} reads; {:.2} MB compared in {:.0} ranges, {:.3} MB written back",
            v(Count::Refreshes),
            v(Count::Asked) / 1e6,
            v(Count::RefreshUs) / 1e3,
            v(Count::Read) / 1e6,
            v(Count::Reads),
            v(Count::AllRead) / 1e6,
            v(Count::AllReads),
            v(Count::Compared) / 1e6,
            v(Count::Compares),
            v(Count::WrittenBack) / 1e6,
        );
        let given: f64 = (0..WHYS).map(|i| c[Count::Why as usize + i]).sum();
        if v(Count::Read) > 0.0 || v(Count::AskUs) > 0.0 {
            let whys: Vec<String> = (0..WHYS)
                .filter(|&i| c[Count::Why as usize + i] > 0.0)
                .map(|i| format!("{} {:.2} MB", WHY_WORDS[i], c[Count::Why as usize + i] / 1e6))
                .collect();
            tracing::debug!(
                "    its refreshes asked what was written for {:.1} ms; read into copies because: {}; no reason given {:.2} MB",
                v(Count::AskUs) / 1e3,
                if whys.is_empty() { "nothing".to_owned() } else { whys.join(", ") },
                (v(Count::Read) - given).max(0.0) / 1e6,
            );
        }
        if (Count::Kept as usize..=Count::Into as usize).any(|i| c[i] > 0.0) {
            tracing::debug!(
                "    owned by the GPU: {:.0} refreshes of its host copies not made ({:.1} MB asked); {:.0} ranges shaders \
                 may write not compared ({:.1} MB); {:.1} of the title's copies done on the card between host copies \
                 ({:.2} MB); {:.3} MB written into its title memory by copies done there",
                v(Count::Kept),
                v(Count::KeptBytes) / 1e6,
                v(Count::Unbacked),
                v(Count::UnbackedBytes) / 1e6,
                v(Count::OnCard),
                v(Count::OnCardBytes) / 1e6,
                v(Count::Into) / 1e6,
            );
        }
    }
    {
        let owned: Vec<(usize, usize)> =
            owned_map().iter().filter(|(_, v)| v.1 == Owner::Pool).map(|(&s, v)| (s, v.0 - s)).collect();
        let [copies, bytes, windows] = crate::memory::shadow::owned_copies();
        let refused: Vec<String> = REFUSED
            .iter()
            .zip(REFUSED_WORDS)
            .filter(|(n, _)| n.load(Relaxed) > 0)
            .map(|(n, w)| format!("{} {w}", n.load(Relaxed)))
            .collect();
        let [taken, taken_bytes] = taken_now();
        tracing::debug!(
            "  memory the GPU owns: {} alias pool ranges ({}) and {taken} taken buffers of the write-combined heap \
             ({:.1} MB); {copies} host copies alive in the card's memory ({:.1} MB), {windows} of them windows \
             outside buffers; since the start: {}",
            owned.len(),
            owned.iter().map(|(b, n)| format!("{b:#x}+{n:#x}")).collect::<Vec<_>>().join(", "),
            taken_bytes as f64 / 1e6,
            bytes as f64 / 1e6,
            if refused.is_empty() { "nothing went through title memory".to_owned() } else { refused.join("; ") },
        );
        if ANY_TAKEN.load(Relaxed) || STALE[0].load(Relaxed) > 0 {
            let frame = [STALE[2].swap(0, Relaxed), STALE[3].swap(0, Relaxed)];
            let readers = stale_readers();
            tracing::debug!(
                "  memory the GPU owns, title memory read inside taken buffers by readers with no path to the card \
                 (stale bytes): per frame {:.1} reads, {:.3} MB; since the start {} reads, {:.2} MB; by reader: {}",
                frame[0] as f64 / frames,
                frame[1] as f64 / 1e6 / frames,
                STALE[0].load(Relaxed),
                STALE[1].load(Relaxed) as f64 / 1e6,
                if readers.is_empty() {
                    "none".to_owned()
                } else {
                    readers.iter().take(12).map(|(at, n, b)| format!("{at} {n} reads {:.2} MB", *b as f64 / 1e6)).collect::<Vec<_>>().join(", ")
                },
            );
        }
    }
}
