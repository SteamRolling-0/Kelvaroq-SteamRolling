// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod buffer_pages;
pub(crate) mod readback;
pub(crate) mod rules;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_D3D12_OPTIONS, D3D12_FEATURE_DATA_D3D12_OPTIONS, D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_FLAGS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_HEAP_TIER_2, ID3D12Heap,
    ID3D12Resource,
};

const PAGE: usize = 64 << 10;

struct Member {
    object: usize,
    end: usize,
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
}

struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
    facts: Facts,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) alone: u32,
    pub(crate) partial: u32,
    pub(crate) laid: u32,
    pub(crate) bytes: u64,
    pub(crate) partners: u32,
    pub(crate) inside: u32,
}

fn facts_of(all: &[Vec<[usize; 2]>], any: &[Vec<bool>], spans: &[(usize, u64, u64)]) -> Vec<Facts> {
    let mut holders: HashMap<[usize; 2], u32> = HashMap::new();
    for pages in all {
        for &page in pages {
            *holders.entry(page).or_default() += 1;
        }
    }
    let within = |a: &[[usize; 2]], b: &[[usize; 2]]| a.iter().all(|p| b.binary_search(p).is_ok());
    let over = |i: usize, j: usize| spans[i].0 == spans[j].0 && spans[i].1 < spans[j].2 && spans[j].1 < spans[i].2;
    (0..all.len())
        .map(|i| {
            let partial: Vec<usize> = (0..all.len())
                .filter(|&j| j != i && any[i][j] && !within(&all[i], &all[j]) && !within(&all[j], &all[i]))
                .collect();
            Facts {
                alone: all[i].iter().filter(|p| holders.get(*p).is_some_and(|&h| h == 1)).count() as u32,
                partial: partial.len() as u32,
                laid: partial.iter().filter(|&&j| over(i, j)).count() as u32,
                bytes: spans[i].2 - spans[i].1,
                partners: (0..all.len()).filter(|&j| j != i && any[i][j]).count() as u32,
                inside: (0..all.len())
                    .filter(|&j| {
                        j != i && any[i][j] && within(&all[j], &all[i]) && !within(&all[i], &all[j]) && over(i, j)
                    })
                    .count() as u32,
            }
        })
        .collect()
}

struct Layout {
    range: (usize, usize),
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    places: HashMap<usize, Place>,
    reads: HashMap<usize, usize>,
}

#[derive(Default)]
struct State {
    members: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    aside: Vec<Option<ID3D12Heap>>,
    refused: Vec<(usize, usize, u64)>,
}
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn drop_outside() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_ALIAS_DROP_OUTSIDE").is_ok_and(|v| v.trim() == "0");
        tracing::info!(
            "alias pool: heaps let go under its lock released {} (KELVAROQ_ALIAS_DROP_OUTSIDE)",
            if on { "once it is let go" } else { "under it" }
        );
        on
    })
}

struct Released<H = ID3D12Heap> {
    later: bool,
    heaps: Vec<H>,
}

impl Released {
    fn new() -> Self {
        Self::with(drop_outside())
    }
}

impl<H> Released<H> {
    fn with(later: bool) -> Self {
        Self { later, heaps: Vec::new() }
    }

    fn push(&mut self, heap: H) {
        if self.later {
            self.heaps.push(heap);
        }
    }

    fn extend(&mut self, heaps: impl IntoIterator<Item = H>) {
        for heap in heaps {
            self.push(heap);
        }
    }

    fn flush(&mut self) {
        self.heaps.clear();
    }
}

const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
const LATE: usize = 3;
const UNLIKE: usize = 4;
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
const REUSED: usize = 8;
const REUSED_BYTES: usize = 9;
const COUNTS: usize = 10;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

static RULES_LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn reuse_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_ALIAS_REUSE").map_or(true, |v| v.trim() != "0"))
}

pub(crate) fn member(object: usize, address: usize, end: usize, desc: D3D12_RESOURCE_DESC, casts: Box<[u32]>) {
    if crate::memory::regions::pool_range_of(address).is_none() {
        return;
    }
    state().get_or_insert_with(State::default).members.insert(address, Member { object, end, desc, casts });
}

pub(crate) fn gone(object: usize, address: usize) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    if s.members.get(&address).is_some_and(|m| m.object == object) {
        s.members.remove(&address);
    }
}

pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, desc);
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Relaxed);
    }
    found
}

pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size));
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Relaxed);
    }
    found
}

pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a resource placed in its heap could not be made to hold the heap: made on its own (said once)"));
            false
        }
    }
}

pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    (a.Dimension, a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format, a.SampleDesc.Count, a.SampleDesc.Quality, a.Flags)
        == (b.Dimension, b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format, b.SampleDesc.Count, b.SampleDesc.Quality, b.Flags)
}

pub(crate) fn facts(address: usize) -> Option<Facts> {
    let range = crate::memory::regions::pool_range_of(address)?;
    if !crate::memory::card_budget::share_pool() {
        return None;
    }
    let placement = crate::memory::regions::pool_placements();
    let mut released = Released::new();
    let mut g = state();
    let s = g.as_mut()?;
    layout_of(s, range, placement, &mut released)?.places.get(&address).map(|p| p.facts)
}

pub(crate) fn read_source(address: usize) -> bool {
    let Some(range) = crate::memory::regions::pool_range_of(address) else { return false };
    if !crate::memory::card_budget::share_pool() {
        return false;
    }
    let placement = crate::memory::regions::pool_placements();
    let mut released = Released::new();
    let mut g = state();
    let Some(s) = g.as_mut() else { return false };
    layout_of(s, range, placement, &mut released).is_some_and(|l| l.reads.contains_key(&address))
}

pub(crate) fn written_through(object: usize, address: usize) -> Option<usize> {
    let range = crate::memory::regions::pool_range_of(address)?;
    let placement = crate::memory::regions::pool_placements();
    let g = state();
    let s = g.as_ref()?;
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let from = *layout.reads.get(&address)?;
    let alive = |at: usize| s.members.get(&at).filter(|m| layout.places.get(&at).is_some_and(|p| same(&p.desc, &m.desc)));
    alive(address).filter(|m| m.object == object)?;
    alive(from).map(|m| m.object)
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let range = crate::memory::regions::pool_range_of(address)?;
    if !crate::memory::card_budget::share_pool() {
        return None;
    }
    let placement = crate::memory::regions::pool_placements();
    let mut released = Released::new();
    let mut g = state();
    let s = g.as_mut()?;
    let layout = layout_of(s, range, placement, &mut released)?;
    let Some(place) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    if !same(&place.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    Some((layout.heaps[place.heap].clone(), place.offset))
}

fn layout_of<'s>(
    s: &'s mut State,
    range: (usize, usize),
    placement: u64,
    released: &mut Released,
) -> Option<&'s Layout> {
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        let live = crate::memory::regions::pool_ranges();
        let (keep, retired): (Vec<Layout>, Vec<Layout>) =
            std::mem::take(&mut s.layouts).into_iter().partition(|l| l.placement == placement && live.contains(&l.range));
        s.layouts = keep;
        let mut retired_heaps = Vec::new();
        if reuse_on() {
            for l in retired {
                let alive = l.places.keys().filter(|a| s.members.contains_key(a)).count();
                tracing::info!(
                    "alias pool: the layout of {:#x}+{:#x} (placement {}) retired with {} of its {} members' title objects \
                     alive; its heaps set aside for the next layout",
                    l.range.0,
                    l.range.1 - l.range.0,
                    l.placement,
                    alive,
                    l.places.len()
                );
                for (n, heap) in l.heaps.into_iter().enumerate() {
                    if s.aside.len() <= n {
                        s.aside.resize(n + 1, None);
                    }
                    let larger = s.aside[n].as_ref().is_none_or(|h| heap_size(h) < heap_size(&heap));
                    if larger {
                        released.extend(s.aside[n].replace(heap));
                    } else {
                        released.push(heap);
                    }
                }
            }
        } else {
            retired_heaps = retired.into_iter().flat_map(|l| l.heaps).collect();
        }
        let made = 'made: {
            s.refused.retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
            if s.refused.contains(&(range.0, range.1, placement)) {
                break 'made false;
            }
            match lay_out(&s.members, range, placement, &mut s.aside, released) {
                Ok(layout) => s.layouts.push(layout),
                Err(Why::Busy) => {
                    COUNT[BUSY].fetch_add(1, Relaxed);
                    break 'made false;
                }
                Err(Why::NoHeap) => {
                    COUNT[NO_HEAP].fetch_add(1, Relaxed);
                    s.refused.push((range.0, range.1, placement));
                    break 'made false;
                }
            }
            true
        };
        released.extend(retired_heaps);
        if !made {
            return None;
        }
    }
    s.layouts.iter().find(|l| l.range == range && l.placement == placement)
}

enum Why {
    Busy,
    NoHeap,
}

fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 != 0 {
        0
    } else {
        1
    }
}

fn lay_out(
    members: &BTreeMap<usize, Member>,
    range: (usize, usize),
    placement: u64,
    aside: &mut [Option<ID3D12Heap>],
    released: &mut Released,
) -> Result<Layout, Why> {
    let host = crate::host::host().ok_or(Why::NoHeap)?;
    let pages = crate::memory::regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    let under_at = |from: usize, to: usize| {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(move |p| p.0 < to)
    };
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let one_heap = unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&raw mut options).cast(),
            size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS>() as u32,
        )
    }
    .is_ok()
        && options.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0;
    let whole = rules::whole_pages();
    let crowded = if whole {
        crowded_pages(members.range(range.0..range.1).map(|(&address, m)| (address, m.end)))
    } else {
        HashSet::new()
    };
    let mut ones: Vec<One> = Vec::new();
    let mut all_pages: Vec<Vec<[usize; 2]>> = Vec::new();
    let mut whole_pages: Vec<Vec<[usize; 2]>> = Vec::new();
    let mut console: Vec<Console> = Vec::new();
    for (&address, m) in members.range(range.0..range.1) {
        let (mut all, mut alone) = (Vec::new(), Vec::new());
        let mut on_pages = Vec::new();
        let start = under_at(address, m.end).next().filter(|p| p.0 == address & !(PAGE - 1)).map(|p| (p.1, address % PAGE));
        for &(page_at, page) in under_at(address, m.end) {
            all.push(page);
            if !crowded.contains(&page_at) {
                alone.push(page);
            }
            on_pages.push((page, address.max(page_at) - page_at, m.end.min(page_at + PAGE) - page_at));
        }
        if all.is_empty() {
            continue;
        }
        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[m.desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                continue;
            }
            let castable = castable_info(host, &m.desc, &m.casts);
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment.max(castable.map_or(0, |c| c.1)).max(PAGE as u64),
            )
        };
        for list in [&mut all, &mut alone] {
            list.sort_unstable();
            list.dedup();
        }
        all_pages.push(all);
        whole_pages.push(alone);
        console.push(Console { on_pages, bytes: (m.end - address) as u64 });
        ones.push(One { address, desc: m.desc, size, alignment, heap: if one_heap { 0 } else { kind(&m.desc) }, start });
    }
    let heaps_n = if one_heap { 1 } else { 3 };
    let table = rule_table(&ones, &all_pages, &whole_pages);
    let bound = rules::common_bytes_bound();
    let shore = rules::isolate_shore();
    let room = (bound || shore).then(|| overlap_rooms(&ones, &console, bound, shore));
    let (offsets, placed) = pack_within(&ones, &table.shares, room.as_deref(), heaps_n);
    let (offsets, placed) = buffer_pages::guard(
        buffer_pages::enabled(),
        &ones,
        &console,
        &table.shares,
        room.as_deref(),
        offsets,
        placed,
    );
    let every: u64 = pack(&ones, &table.any, heaps_n).1.iter().map(|there| heap_bytes(&ones, there).0).sum();
    let (unbounded, held_pairs) = match &room {
        Some(room) => (
            pack(&ones, &table.shares, heaps_n).1.iter().map(|there| heap_bytes(&ones, there).0).sum::<u64>(),
            bounded_pairs(&ones, &table.shares, room),
        ),
        None => (0, 0),
    };
    RULES_LAST[0].store(table.refused.iter().sum(), Relaxed);
    RULES_LAST[1].store(every, Relaxed);
    for (why, &n) in rules::PAIR_RULES.iter().zip(&table.refused) {
        rules::pairs_refused(*why, n);
    }
    let flags: [D3D12_HEAP_FLAGS; 3] = if one_heap {
        [D3D12_HEAP_FLAG_NONE; 3]
    } else {
        [D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS]
    };
    let mut heaps: Vec<ID3D12Heap> = Vec::new();
    let mut held = 0u64;
    for (n, there) in placed.iter().enumerate() {
        let (bytes, alignment) = heap_bytes(&ones, there);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: bytes,
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: alignment,
            Flags: flags[n],
        };
        if let Some(h) = aside.get_mut(n).and_then(Option::take) {
            let had = unsafe { h.GetDesc() };
            if had.SizeInBytes >= bytes && had.Alignment >= alignment && had.Flags == flags[n] {
                COUNT[REUSED].fetch_add(1, Relaxed);
                COUNT[REUSED_BYTES].fetch_add(had.SizeInBytes, Relaxed);
                tracing::info!(
                    "alias pool: the heap set aside taken again for {:#x}+{:#x}, heap {n}: {} MB of which {} MB laid out; no \
                     heap made (KELVAROQ_ALIAS_REUSE)",
                    range.0,
                    range.1 - range.0,
                    had.SizeInBytes >> 20,
                    bytes >> 20
                );
                held += had.SizeInBytes;
                heaps.push(h);
                continue;
            }
            released.push(h);
        }
        released.flush();
        crate::memory::card_budget::required_heap(desc.SizeInBytes);
        let mut heap: Option<ID3D12Heap> = None;
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: no heap for its host copies: each gets memory of its own"
            );
            released.extend(heaps);
            return Err(Why::NoHeap);
        };
        crate::memory::host_pools::heap(crate::memory::host_pools::Pool::AliasPool, &heap);
        crate::host::name(&heap, || format!("the alias pool {:#x}+{:#x}, heap {n}", range.0, range.1 - range.0));
        held += desc.SizeInBytes;
        heaps.push(heap);
    }
    let own: u64 = ones.iter().map(|o| o.size).sum();
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(held, Relaxed);
    tracing::debug!(
        "alias pool: {:#x}+{:#x} laid out on the host: {} members of {} with pages under them, {} MB with memory of its \
         own each, {} MB in {} heap(s), members overlapping only where the title has them share a page",
        range.0,
        range.1 - range.0,
        ones.len(),
        members.range(range.0..range.1).count(),
        own >> 20,
        held >> 20,
        heaps.len(),
    );
    let spans: Vec<(usize, u64, u64)> = ones.iter().zip(&offsets).map(|(o, &at)| (o.heap, at, at + o.size)).collect();
    let facts = facts_of(&all_pages, &table.any, &spans);
    let with_partial = facts.iter().filter(|f| f.partial > 0).count();
    let (laid, laid_bytes) =
        facts.iter().filter(|f| f.laid > 0).fold((0usize, 0u64), |(n, bytes), f| (n + 1, bytes + f.bytes));
    let (partnered, partnered_bytes) =
        facts.iter().filter(|f| f.partners > 0).fold((0usize, 0u64), |(n, bytes), f| (n + 1, bytes + f.bytes));
    let (holding, holding_bytes) = facts
        .iter()
        .filter(|f| f.inside > 0 && f.partial == 0)
        .fold((0usize, 0u64), |(n, bytes), f| (n + 1, bytes + f.bytes));
    tracing::info!(
        "alias pool rules: {:#x}+{:#x} laid out, {} members; pairs sharing a page kept apart: {} only crowded pages, {} \
         the same pages under another layout ({} more such pairs left sharing by KELVAROQ_ALIAS_SAME_PAGES=0), {} read \
         under another layout and copied at their reads ({} more such pairs left to the other rules by \
         KELVAROQ_ALIAS_COPY_OTHER_LAYOUT=0); {} MB in its heaps, {} MB if every pair sharing a page had shared; {} \
         members with a partial partner, {} with one laid over them ({} MB), {} with only nested ones ({} MB), {} sharing a \
         page with another ({} MB); {}",
        range.0,
        range.1 - range.0,
        ones.len(),
        table.refused[0],
        table.refused[1],
        table.same_layout_sharing,
        table.refused[2],
        table.read_through_left,
        held >> 20,
        RULES_LAST[1].load(Relaxed) >> 20,
        with_partial,
        laid,
        laid_bytes >> 20,
        holding,
        holding_bytes >> 20,
        partnered,
        partnered_bytes >> 20,
        if room.is_some() {
            format!(
                "overlap limits (common bytes {bound}, shore {shore}): {held_pairs} pairs held to less than the \
                 smaller, {} MB in its heaps without limits",
                unbounded >> 20
            )
        } else {
            "overlaps not held to the bytes the console has in common (KELVAROQ_ALIAS_COMMON_BYTES=0)".to_owned()
        },
    );
    let places = ones
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, Place { heap: o.heap, offset: offsets[i], desc: o.desc, facts: facts[i] }))
        .collect();
    let reads = read_sources(&ones, &table.reads);
    Ok(Layout { range, placement, heaps, places, reads })
}

fn heap_size(h: &ID3D12Heap) -> u64 {
    unsafe { h.GetDesc() }.SizeInBytes
}

#[derive(Clone)]
struct One {
    address: usize,
    desc: D3D12_RESOURCE_DESC,
    size: u64,
    alignment: u64,
    heap: usize,
    start: Option<([usize; 2], usize)>,
}

struct Console {
    on_pages: Vec<([usize; 2], usize, usize)>,
    bytes: u64,
}

fn common_bytes(console: &[Console]) -> Vec<Vec<u64>> {
    let mut by_page: HashMap<[usize; 2], Vec<(usize, usize, usize)>> = HashMap::new();
    for (i, c) in console.iter().enumerate() {
        for &(page, from, to) in &c.on_pages {
            by_page.entry(page).or_default().push((i, from, to));
        }
    }
    let mut common = vec![vec![0u64; console.len()]; console.len()];
    for there in by_page.values_mut() {
        if there.windows(2).any(|w| w[0].0 == w[1].0) {
            there.sort_unstable();
            there.dedup_by(|later, earlier| {
                if earlier.0 == later.0 && later.1 <= earlier.2 {
                    earlier.2 = earlier.2.max(later.2);
                    true
                } else {
                    false
                }
            });
        }
        for &(i, a0, a1) in there.iter() {
            for &(j, b0, b1) in there.iter() {
                if i != j && a1.min(b1) > a0.max(b0) {
                    common[i][j] += (a1.min(b1) - a0.max(b0)) as u64;
                }
            }
        }
    }
    common
}

fn overlap_rooms(ones: &[One], console: &[Console], bound: bool, shore: bool) -> Vec<Vec<u64>> {
    let common = common_bytes(console);
    (0..ones.len())
        .map(|i| {
            (0..ones.len())
                .map(|j| {
                    let bytes = common[i][j];
                    if shore && bytes < console[i].bytes.max(console[j].bytes)
                        && rules::shore_pair(&ones[i].desc, &ones[j].desc)
                    {
                        0
                    } else if bound {
                        rules::overlap_room(bytes, (console[i].bytes, ones[i].size), (console[j].bytes, ones[j].size))
                    } else {
                        ones[i].size.min(ones[j].size)
                    }
                })
                .collect()
        })
        .collect()
}

fn bounded_pairs(ones: &[One], shares: &[Vec<bool>], room: &[Vec<u64>]) -> u64 {
    let n = ones.len();
    (0..n)
        .flat_map(|i| (i + 1..n).map(move |j| (i, j)))
        .filter(|&(i, j)| shares[i][j] && room[i][j] < ones[i].size.min(ones[j].size))
        .count() as u64
}

fn read_sources(ones: &[One], reads: &[(usize, usize)]) -> HashMap<usize, usize> {
    let mut writers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(reader, writer) in reads {
        writers.entry(reader).or_default().push(writer);
    }
    writers
        .into_iter()
        .filter_map(|(reader, from)| {
            if from.len() > 1 {
                rules::several_writers_said(&ones[reader].desc, from.len());
                return None;
            }
            Some((ones[reader].address, ones[from[0]].address))
        })
        .collect()
}

fn crowded_pages(spans: impl Iterator<Item = (usize, usize)>) -> HashSet<usize> {
    let mut seen: HashMap<usize, u32> = HashMap::new();
    for (address, end) in spans.filter(|s| s.0 < s.1) {
        for page in (address / PAGE)..=((end - 1) / PAGE) {
            *seen.entry(page * PAGE).or_default() += 1;
        }
    }
    seen.into_iter().filter(|&(_, n)| n > 1).map(|(page, _)| page).collect()
}

struct RuleTable {
    shares: Vec<Vec<bool>>,
    any: Vec<Vec<bool>>,
    refused: [u64; 3],
    same_layout_sharing: u64,
    reads: Vec<(usize, usize)>,
    read_through_left: u64,
}

fn rule_table(ones: &[One], all: &[Vec<[usize; 2]>], alone: &[Vec<[usize; 2]>]) -> RuleTable {
    let n = ones.len();
    let mut table = RuleTable {
        shares: vec![vec![false; n]; n],
        any: vec![vec![false; n]; n],
        refused: [0; 3],
        same_layout_sharing: 0,
        reads: Vec::new(),
        read_through_left: 0,
    };
    let member = |i: usize| rules::Member {
        desc: Some(&ones[i].desc),
        pages: &all[i],
        whole: &alone[i],
        start: ones[i].start,
        ..rules::Member::default()
    };
    for i in 0..n {
        for j in i + 1..n {
            let verdict = rules::may_share(&member(i), Some(&member(j)));
            let any = verdict != Err(rules::Refusal::NoCommonPage);
            table.any[i][j] = any;
            table.any[j][i] = any;
            table.shares[i][j] = verdict.is_ok();
            table.shares[j][i] = verdict.is_ok();
            if let Err(why) = verdict
                && let Some(at) = rules::PAIR_RULES.iter().position(|&r| r == why)
            {
                table.refused[at] += 1;
            }
            if rules::same_layout(&member(i), &member(j)) {
                rules::same_layout_said(&ones[i].desc, &ones[j].desc, verdict.is_err());
                table.same_layout_sharing += u64::from(verdict.is_ok());
            }
            if let Some(pair) = rules::start_pair(&member(i), &member(j)) {
                let kept = verdict == Err(rules::Refusal::ReadUnderOtherLayout);
                rules::start_pair_said(&ones[i].desc, &ones[j].desc, pair, kept);
                match pair {
                    Ok(rules::Written::First) if kept => table.reads.push((j, i)),
                    Ok(rules::Written::Second) if kept => table.reads.push((i, j)),
                    Ok(_) => table.read_through_left += 1,
                    Err(_) => {}
                }
            }
        }
    }
    table
}

fn pack(ones: &[One], shares: &[Vec<bool>], heaps_n: usize) -> (Vec<u64>, Vec<Vec<(u64, u64, usize)>>) {
    pack_within(ones, shares, None, heaps_n)
}

fn pack_within(
    ones: &[One],
    shares: &[Vec<bool>],
    room: Option<&[Vec<u64>]>,
    heaps_n: usize,
) -> (Vec<u64>, Vec<Vec<(u64, u64, usize)>>) {
    let mut order: Vec<usize> = (0..ones.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(ones[i].size), ones[i].address));
    let mut placed: Vec<Vec<(u64, u64, usize)>> = vec![Vec::new(); heaps_n];
    let mut ends: Vec<Vec<u64>> = vec![vec![0]; heaps_n];
    let mut offsets = vec![0u64; ones.len()];
    for &i in &order {
        let one = &ones[i];
        let there = &mut placed[one.heap];
        let at = ends[one.heap]
            .iter()
            .map(|&end| end.next_multiple_of(one.alignment))
            .find(|&at| {
                there.iter().all(|&(from, to, j)| {
                    let (low, high) = (from.max(at), to.min(at + one.size));
                    high <= low || (shares[i][j] && room.is_none_or(|room| high - low <= room[i][j]))
                })
            })
            .unwrap_or(0);
        offsets[i] = at;
        there.push((at, at + one.size, i));
        let end = at + one.size;
        let ends = &mut ends[one.heap];
        if let Err(spot) = ends.binary_search(&end) {
            ends.insert(spot, end);
        }
    }
    (offsets, placed)
}

fn heap_bytes(ones: &[One], there: &[(u64, u64, usize)]) -> (u64, u64) {
    let top = there.iter().map(|p| p.1).max().unwrap_or(0).max(PAGE as u64).next_multiple_of(PAGE as u64);
    let alignment = there.iter().map(|p| ones[p.2].alignment).max().unwrap_or(PAGE as u64);
    (top.next_multiple_of(alignment), alignment)
}

fn castable_info(host: &crate::host::Host, desc: &D3D12_RESOURCE_DESC, casts: &[u32]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_MIP_REGION, D3D12_RESOURCE_DESC1, ID3D12Device12};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    use windows::core::Interface;
    if casts.is_empty() {
        return None;
    }
    let device: ID3D12Device12 = host.device.cast().ok()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: desc.Alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let formats: Vec<DXGI_FORMAT> = casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
    let (count, list) = (formats.len() as u32, formats.as_ptr());
    let info = unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0).then_some((info.SizeInBytes, info.Alignment))
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let members = state().as_ref().map_or(0, |s| s.members.len());
    tracing::debug!(
        "memory of the alias pool, shared on the host (on: {}): {members} title objects in it now; layouts made {}, the last \
         of {} members, {} MB with memory of its own each, {} MB in its heaps; host copies placed in a heap since the start: \
         {} textures, {} buffers; made with memory of their own: {} not in the layout (made after it), {} of another \
         description than laid out, {} whose placement the host refused (each expected 0); layouts put off because the \
         pages' table was busy {}, heaps refused {}; heaps taken again {} ({} MB)",
        u8::from(crate::memory::card_budget::share_pool()),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        c[PLACED_TEXTURES],
        c[PLACED_BUFFERS],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
        c[REUSED],
        c[REUSED_BYTES] >> 20,
    );
}
