// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

const TILE: u64 = D3D12_TILED_RESOURCE_TILE_SIZE_IN_BYTES as u64;

const IDLE_US: u64 = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    Positions = 0,
    Structures = 1,
    Geometry = 2,
}

const CLASSES: usize = 3;

impl Class {
    fn pool(self) -> crate::memory::host_pools::Pool {
        match self {
            Class::Positions | Class::Structures => crate::memory::host_pools::Pool::RayTracing,
            Class::Geometry => crate::memory::host_pools::Pool::Geometry,
        }
    }

    fn tier(self) -> i32 {
        match self {
            Class::Positions | Class::Structures => D3D12_TILED_RESOURCES_TIER_1.0,
            Class::Geometry => D3D12_TILED_RESOURCES_TIER_2.0,
        }
    }
}

pub(crate) struct Sparse {
    id: u64,
    resource: ID3D12Resource,
    width: u64,
    chunk: u64,
    class: Class,
}

unsafe impl Send for Sparse {}
unsafe impl Sync for Sparse {}

pub(crate) struct Span {
    sparse: Arc<Sparse>,
    first: u32,
    last: u32,
}

struct Chunk {
    users: u32,
    tiles: crate::memory::heaps::Tiles,
    mapped: bool,
    idle_at: Option<u64>,
}

struct Entry {
    resource: ID3D12Resource,
    chunk: u64,
    width: u64,
    class: Class,
    chunks: BTreeMap<u32, Chunk>,
    dead: bool,
    copied: u64,
}

struct Registry {
    buffers: BTreeMap<u64, Entry>,
    next: u64,
    to_map: BTreeSet<(u64, u32)>,
    idle: VecDeque<(u64, u64, u32)>,
    dead: Vec<u64>,
}

unsafe impl Send for Registry {}

static SPARSE: Mutex<Registry> =
    Mutex::new(Registry { buffers: BTreeMap::new(), next: 0, to_map: BTreeSet::new(), idle: VecDeque::new(), dead: Vec::new() });

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    SPARSE.lock().unwrap_or_else(|e| e.into_inner())
}

static PENDING: AtomicBool = AtomicBool::new(false);

static TIER: AtomicI32 = AtomicI32::new(-1);

static BUFFERS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static RESERVED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static HELD: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static MAPPED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static WHOLE: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static REFUSED: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static MAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];
static UNMAPS: [AtomicU64; CLASSES] = [const { AtomicU64::new(0) }; CLASSES];

fn reported_tier(device: &ID3D12Device) -> i32 {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    if asked.is_ok() {
        options.TiledResourcesTier.0
    } else {
        0
    }
}

fn effective_tier(compat: bool, vendor: u32, setting: Option<&str>, reported: i32) -> i32 {
    if compat && vendor == crate::platform::compat::NVIDIA && setting.map(str::trim) != Some("1") {
        0
    } else {
        reported
    }
}

pub(crate) fn configure_compat(device: &ID3D12Device, vendor: u32) {
    let compat = crate::platform::compat::active();
    if !compat {
        return;
    }
    let reported = reported_tier(device);
    let setting = std::env::var("KELVAROQ_WINE_TILED").ok();
    let tier = effective_tier(compat, vendor, setting.as_deref(), reported);
    TIER.store(tier, Ordering::Relaxed);
    tracing::info!(
        vendor,
        reported,
        tier,
        "Host compatibility: tiled resources {} (KELVAROQ_WINE_TILED)",
        if tier > 0 { "enabled" } else { "disabled" }
    );
}

fn tier(device: &ID3D12Device) -> i32 {
    let known = TIER.load(Ordering::Relaxed);
    if known >= 0 {
        return known;
    }
    let tier = reported_tier(device);
    TIER.store(tier, Ordering::Relaxed);
    if tier < D3D12_TILED_RESOURCES_TIER_1.0 {
        tracing::warn!(
            tier,
            "no tiled resources on the host device: ray tracing's structure memory and positions' pool and the buffers of \
             streamed geometry are made whole"
        );
    } else {
        tracing::info!(
            tier,
            "tiled resources on the host device: ray tracing's structure memory and positions' pool are reserved buffers, \
             mapped where they are used; the buffers of streamed geometry too from tier 2"
        );
    }
    tier
}

pub(crate) fn whole(class: Class) {
    WHOLE[class as usize].fetch_add(1, Ordering::Relaxed);
}

impl Sparse {
    pub(crate) fn new(size: u64, chunk: u64, state: D3D12_RESOURCE_STATES, class: Class) -> Option<Arc<Sparse>> {
        let host = crate::host::host()?;
        if tier(&host.device) < class.tier() || chunk == 0 || !chunk.is_multiple_of(TILE) {
            return None;
        }
        let width = size.max(1).next_multiple_of(chunk);
        if width / chunk > u64::from(u32::MAX) {
            return None;
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: width,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let r = unsafe { host.device.CreateReservedResource(&desc, state, None, &mut made) };
        let Some(resource) = r.as_ref().ok().and(made) else {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(error = ?r.err(), size, "a reserved buffer could not be made: made whole instead (said once)");
            });
            return None;
        };
        let id = {
            let mut r = registry();
            let id = r.next;
            r.next += 1;
            r.buffers.insert(
                id,
                Entry { resource: resource.clone(), chunk, width, class, chunks: BTreeMap::new(), dead: false, copied: 0 },
            );
            id
        };
        BUFFERS[class as usize].fetch_add(1, Ordering::Relaxed);
        RESERVED[class as usize].fetch_add(width, Ordering::Relaxed);
        Some(Arc::new(Sparse { id, resource, width, chunk, class }))
    }

    pub(crate) fn resource(&self) -> &ID3D12Resource {
        &self.resource
    }

    pub(crate) fn span(self: &Arc<Self>, at: u64, len: u64) -> Option<Span> {
        if at >= self.width {
            return None;
        }
        let end = (at + len.max(1)).min(self.width);
        let (first, last) = ((at / self.chunk) as u32, ((end - 1) / self.chunk) as u32);
        let host = crate::host::host()?;
        let mut r = registry();
        let Registry { buffers, to_map, .. } = &mut *r;
        let entry = buffers.get_mut(&self.id)?;
        for c in first..=last {
            if let Some(k) = entry.chunks.get_mut(&c) {
                k.users += 1;
                k.idle_at = None;
                continue;
            }
            match crate::memory::heaps::tiles(&host.device, crate::memory::heaps::Kind::Card, self.class.pool(), self.chunk) {
                Some(tiles) => {
                    entry.chunks.insert(c, Chunk { users: 1, tiles, mapped: false, idle_at: None });
                    to_map.insert((self.id, c));
                    HELD[self.class as usize].fetch_add(self.chunk, Ordering::Relaxed);
                }
                None => {
                    if c > first {
                        release(&mut r, self.id, first, c - 1);
                    }
                    REFUSED[self.class as usize].fetch_add(1, Ordering::Relaxed);
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!(
                            bytes = self.chunk,
                            "no heap memory for a chunk of a reserved buffer: what would use it is refused (said once, \
                             counted)"
                        );
                    });
                    return None;
                }
            }
        }
        if !r.to_map.is_empty() {
            PENDING.store(true, Ordering::Release);
        }
        Some(Span { sparse: self.clone(), first, last })
    }
}

impl Drop for Sparse {
    fn drop(&mut self) {
        let ended = {
            let mut r = registry();
            let Some(entry) = r.buffers.get_mut(&self.id) else { return };
            let before = entry.chunks.len() as u64;
            entry.chunks.retain(|_, k| k.mapped);
            let freed = before - entry.chunks.len() as u64;
            HELD[self.class as usize].fetch_sub(freed * self.chunk, Ordering::Relaxed);
            if entry.chunks.is_empty() {
                RESERVED[self.class as usize].fetch_sub(self.width, Ordering::Relaxed);
                BUFFERS[self.class as usize].fetch_sub(1, Ordering::Relaxed);
                r.buffers.remove(&self.id).map(|e| e.resource)
            } else {
                entry.dead = true;
                r.dead.push(self.id);
                PENDING.store(true, Ordering::Release);
                None
            }
        };
        if let Some(resource) = ended {
            crate::host::retire(resource);
        }
    }
}

impl Span {
    pub(crate) fn chunks(&self) -> (u64, u32, u32) {
        (self.sparse.id, self.first, self.last)
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        release(&mut registry(), self.sparse.id, self.first, self.last);
    }
}

fn release(r: &mut Registry, id: u64, first: u32, last: u32) {
    let Registry { buffers, to_map, idle, .. } = r;
    let Some(entry) = buffers.get_mut(&id) else { return };
    let now = crate::host::now_us();
    for c in first..=last {
        let Some(k) = entry.chunks.get_mut(&c) else { continue };
        k.users = k.users.saturating_sub(1);
        if k.users > 0 {
            continue;
        }
        if k.mapped {
            k.idle_at = Some(now);
            idle.push_back((now, id, c));
            PENDING.store(true, Ordering::Release);
        } else {
            entry.chunks.remove(&c);
            to_map.remove(&(id, c));
            HELD[entry.class as usize].fetch_sub(entry.chunk, Ordering::Relaxed);
        }
    }
}

pub(crate) fn copied<'a>(resources: impl IntoIterator<Item = &'a ID3D12Resource>, value: u64) {
    let mut raws: Vec<usize> = resources.into_iter().map(|r| r.as_raw() as usize).collect();
    raws.sort_unstable();
    raws.dedup();
    let mut r = registry();
    for e in r.buffers.values_mut() {
        if raws.binary_search(&(e.resource.as_raw() as usize)).is_ok() {
            e.copied = e.copied.max(value);
        }
    }
}

struct Op {
    resource: ID3D12Resource,
    tile: u32,
    tiles: u32,
    heap: Option<(ID3D12Heap, u32)>,
}

unsafe impl Send for Op {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TileRun {
    resource: usize,
    tile: u32,
    tiles: u32,
    heap: Option<(usize, u32)>,
}

/// Combine adjacent one-dimensional tile ranges when both the resource range
/// and (for mappings) the physical heap range are contiguous.
fn merge_tile_runs(previous: TileRun, next: TileRun) -> Option<TileRun> {
    if previous.resource != next.resource
        || previous.tiles == 0
        || next.tiles == 0
        || previous.tile.checked_add(previous.tiles)? != next.tile
    {
        return None;
    }
    match (previous.heap, next.heap) {
        (None, None) => {}
        (Some((previous_heap, previous_offset)), Some((next_heap, next_offset)))
            if previous_heap == next_heap
                && previous_offset.checked_add(previous.tiles)? == next_offset => {}
        _ => return None,
    }
    Some(TileRun {
        resource: previous.resource,
        tile: previous.tile,
        tiles: previous.tiles.checked_add(next.tiles)?,
        heap: previous.heap,
    })
}

fn merge_adjacent_ops(previous: &Op, next: &Op) -> Option<u32> {
    merge_tile_runs(
        TileRun {
            resource: previous.resource.as_raw() as usize,
            tile: previous.tile,
            tiles: previous.tiles,
            heap: previous.heap.as_ref().map(|(heap, at)| (heap.as_raw() as usize, *at)),
        },
        TileRun {
            resource: next.resource.as_raw() as usize,
            tile: next.tile,
            tiles: next.tiles,
            heap: next.heap.as_ref().map(|(heap, at)| (heap.as_raw() as usize, *at)),
        },
    )
    .map(|run| run.tiles)
}

pub(crate) fn send(host: &crate::host::Host) {
    if !PENDING.load(Ordering::Acquire) {
        return;
    }
    let now = crate::host::now_us();
    let (mut maps, mut unmaps) = (Vec::new(), Vec::new());
    let mut geometry = false;
    let mut copies = 0;
    let mut back: Vec<crate::memory::heaps::Tiles> = Vec::new();
    let mut ended: Vec<ID3D12Resource> = Vec::new();
    {
        let mut r = registry();
        let Registry { buffers, to_map, idle, dead, .. } = &mut *r;
        for (id, c) in std::mem::take(to_map) {
            let Some(e) = buffers.get_mut(&id) else { continue };
            let Some(k) = e.chunks.get_mut(&c) else { continue };
            if k.mapped {
                continue;
            }
            k.mapped = true;
            geometry |= e.class == Class::Geometry;
            copies = copies.max(e.copied);
            let tiles = (e.chunk / TILE) as u32;
            maps.push(Op {
                resource: e.resource.clone(),
                tile: c * tiles,
                tiles,
                heap: Some((k.tiles.heap().clone(), (k.tiles.at() / TILE) as u32)),
            });
            MAPPED[e.class as usize].fetch_add(1, Ordering::Relaxed);
            MAPS[e.class as usize].fetch_add(1, Ordering::Relaxed);
        }
        while let Some(&(at, id, c)) = idle.front() {
            if at + IDLE_US > now {
                break;
            }
            idle.pop_front();
            let Some(e) = buffers.get_mut(&id).filter(|e| !e.dead) else { continue };
            if !e.chunks.get(&c).is_some_and(|k| k.mapped && k.users == 0 && k.idle_at == Some(at)) {
                continue;
            }
            let Some(k) = e.chunks.remove(&c) else { continue };
            geometry |= e.class == Class::Geometry;
            copies = copies.max(e.copied);
            let tiles = (e.chunk / TILE) as u32;
            unmaps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: None });
            back.push(k.tiles);
            let class = e.class as usize;
            MAPPED[class].fetch_sub(1, Ordering::Relaxed);
            UNMAPS[class].fetch_add(1, Ordering::Relaxed);
            HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
        }
        for id in std::mem::take(dead) {
            let Some(e) = buffers.remove(&id) else { continue };
            let (tiles, class) = ((e.chunk / TILE) as u32, e.class as usize);
            if !e.chunks.is_empty() {
                geometry |= e.class == Class::Geometry;
                copies = copies.max(e.copied);
            }
            for (c, k) in e.chunks {
                unmaps.push(Op { resource: e.resource.clone(), tile: c * tiles, tiles, heap: None });
                back.push(k.tiles);
                MAPPED[class].fetch_sub(1, Ordering::Relaxed);
                UNMAPS[class].fetch_add(1, Ordering::Relaxed);
                HELD[class].fetch_sub(e.chunk, Ordering::Relaxed);
            }
            RESERVED[class].fetch_sub(e.width, Ordering::Relaxed);
            BUFFERS[class].fetch_sub(1, Ordering::Relaxed);
            ended.push(e.resource);
        }
        PENDING.store(!to_map.is_empty() || !idle.is_empty() || !dead.is_empty(), Ordering::Release);
    }
    if !unmaps.is_empty() || !maps.is_empty() {
        host.tiles_behind_copies(copies);
    }
    if !unmaps.is_empty() {
        host.tiles_send(true, Box::new(move |queue| update(queue, &mut unmaps)));
    }
    if !maps.is_empty() {
        host.tiles_send(false, Box::new(move |queue| update(queue, &mut maps)));
    }
    if geometry {
        host.geometry_tiles_sent();
    }
    if !back.is_empty() || !ended.is_empty() {
        crate::host::retire((ended, back));
    }
}

fn update(queue: &ID3D12CommandQueue, ops: &mut Vec<Op>) {
    let key = |o: &Op| (o.resource.as_raw() as usize, o.heap.as_ref().map_or(0, |h| h.0.as_raw() as usize));
    // Include the virtual tile index in the sort so adjacent ranges are
    // considered in resource order even when an idle/unmap batch was queued
    // from unrelated release sites.
    ops.sort_by_key(|op| (key(op), op.tile));
    let mut merged: Vec<Op> = Vec::with_capacity(ops.len());
    for op in std::mem::take(ops) {
        if let Some(previous) = merged.last_mut()
            && let Some(tiles) = merge_adjacent_ops(previous, &op)
        {
            previous.tiles = tiles;
        } else {
            merged.push(op);
        }
    }
    *ops = merged;
    let ops = ops.as_slice();
    let unmap = ops.first().is_some_and(|o| o.heap.is_none());
    let (mut calls, mut regions, mut tiles) = (0u32, 0u32, 0u32);
    for group in ops.chunk_by(|a, b| key(a) == key(b)) {
        calls += 1;
        regions = regions.saturating_add(group.len() as u32);
        for o in group {
            tiles = tiles.saturating_add(o.tiles);
        }
        let coords: Vec<D3D12_TILED_RESOURCE_COORDINATE> =
            group.iter().map(|o| D3D12_TILED_RESOURCE_COORDINATE { X: o.tile, Y: 0, Z: 0, Subresource: 0 }).collect();
        let sizes: Vec<D3D12_TILE_REGION_SIZE> =
            group.iter().map(|o| D3D12_TILE_REGION_SIZE { NumTiles: o.tiles, UseBox: false.into(), ..Default::default() }).collect();
        let flags: Vec<D3D12_TILE_RANGE_FLAGS> = group
            .iter()
            .map(|o| if o.heap.is_some() { D3D12_TILE_RANGE_FLAG_NONE } else { D3D12_TILE_RANGE_FLAG_NULL })
            .collect();
        let offsets: Vec<u32> = group.iter().map(|o| o.heap.as_ref().map_or(0, |h| h.1)).collect();
        let counts: Vec<u32> = group.iter().map(|o| o.tiles).collect();
        let n = group.len() as u32;
        unsafe {
            queue.UpdateTileMappings(
                &group[0].resource,
                n,
                Some(coords.as_ptr()),
                Some(sizes.as_ptr()),
                group[0].heap.as_ref().map(|h| &h.0),
                n,
                Some(flags.as_ptr()),
                Some(offsets.as_ptr()),
                Some(counts.as_ptr()),
                D3D12_TILE_MAPPING_FLAG_NONE,
            );
        }
    }
    crate::host::queue_trail::tiles(queue, unmap, calls, regions, tiles);
}

#[cfg(feature = "diagnostics")]
pub(crate) struct Counts {
    pub(crate) tier: i32,
    pub(crate) buffers: u64,
    pub(crate) reserved: u64,
    pub(crate) held: u64,
    pub(crate) mapped: u64,
    pub(crate) whole: u64,
    pub(crate) refused: u64,
    pub(crate) maps: u64,
    pub(crate) unmaps: u64,
}

#[cfg(feature = "diagnostics")]
pub(crate) fn counts(class: Class) -> Counts {
    let i = class as usize;
    let get = |a: &[AtomicU64; CLASSES]| a[i].load(Ordering::Relaxed);
    Counts {
        tier: TIER.load(Ordering::Relaxed).max(0),
        buffers: get(&BUFFERS),
        reserved: get(&RESERVED),
        held: get(&HELD),
        mapped: get(&MAPPED),
        whole: get(&WHOLE),
        refused: get(&REFUSED),
        maps: MAPS[i].swap(0, Ordering::Relaxed),
        unmaps: UNMAPS[i].swap(0, Ordering::Relaxed),
    }
}
#[cfg(test)]
mod tile_run_tests {
    use super::{TileRun, merge_tile_runs};

    #[test]
    fn adjacent_unmapped_resource_tiles_are_coalesced() {
        let first = TileRun { resource: 1, tile: 8, tiles: 4, heap: None };
        let next = TileRun { resource: 1, tile: 12, tiles: 4, heap: None };
        assert_eq!(
            merge_tile_runs(first, next),
            Some(TileRun { resource: 1, tile: 8, tiles: 8, heap: None })
        );
    }

    #[test]
    fn mapped_ranges_require_both_resource_and_heap_contiguity() {
        let first = TileRun { resource: 1, tile: 8, tiles: 4, heap: Some((9, 32)) };
        let contiguous = TileRun { resource: 1, tile: 12, tiles: 4, heap: Some((9, 36)) };
        assert_eq!(merge_tile_runs(first, contiguous).unwrap().tiles, 8);

        let heap_gap = TileRun { heap: Some((9, 37)), ..contiguous };
        assert!(merge_tile_runs(first, heap_gap).is_none());

        let other_heap = TileRun { heap: Some((10, 36)), ..contiguous };
        assert!(merge_tile_runs(first, other_heap).is_none());
    }

    #[test]
    fn resource_gaps_and_resource_changes_are_not_coalesced() {
        let first = TileRun { resource: 1, tile: 8, tiles: 4, heap: None };
        assert!(merge_tile_runs(first, TileRun { tile: 13, ..first }).is_none());
        assert!(merge_tile_runs(first, TileRun { resource: 2, tile: 12, ..first }).is_none());
    }

    #[test]
    fn mapping_and_unmapping_ranges_are_never_mixed() {
        let mapped = TileRun { resource: 1, tile: 0, tiles: 4, heap: Some((7, 0)) };
        let unmapped = TileRun { resource: 1, tile: 4, tiles: 4, heap: None };
        assert!(merge_tile_runs(mapped, unmapped).is_none());
    }

    #[test]
    fn tile_count_and_heap_offset_overflow_refuse_to_merge() {
        let max = TileRun { resource: 1, tile: u32::MAX - 1, tiles: 1, heap: Some((3, u32::MAX)) };
        let next = TileRun { resource: 1, tile: u32::MAX, tiles: 1, heap: Some((3, u32::MAX)) };
        assert!(merge_tile_runs(max, next).is_none());

        let overflow = TileRun { resource: 1, tile: 10, tiles: u32::MAX, heap: None };
        let after = TileRun { resource: 1, tile: u32::MAX.wrapping_add(10), tiles: 1, heap: None };
        assert!(merge_tile_runs(overflow, after).is_none());
    }
}

