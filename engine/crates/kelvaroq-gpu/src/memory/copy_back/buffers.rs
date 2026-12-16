// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::HostList;
use crate::textures::resource::HostTexture;

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

macro_rules! once_by {
    ($case:expr, $($arg:tt)*) => {{
        static ONCE: [std::sync::Once; CASES] = [const { std::sync::Once::new() }; CASES];
        ONCE[$case as usize].call_once(|| tracing::warn!($($arg)*));
    }};
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Case {
    RegionMap = 0,
    QueryTarget = 1,
    WaterTarget = 2,
    Item = 3,
    ReadMap = 4,
}

const CASES: usize = 5;

struct Block {
    buffer: ID3D12Resource,
    data: usize,
    size: u64,
}

impl Block {
    fn make(size: u64) -> Option<Block> {
        let host = crate::host::host()?;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size.max(1),
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut buffer: Option<ID3D12Resource> = None;
        let made = unsafe {
            host.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
        };
        if let Err(e) = made {
            once!(error = %e, size, "readback buffers: none could be made for a texture the card writes and the CPU reads (said once)");
            return None;
        }
        let buffer = buffer?;
        crate::memory::host_pools::committed(crate::memory::host_pools::Pool::ReadBack, &heap, &buffer);
        let mut data = std::ptr::null_mut();
        unsafe {
            if buffer.Map(0, None, Some(&mut data)).is_err() || data.is_null() {
                return None;
            }
            std::ptr::write_bytes(data.cast::<u8>(), 0, size as usize);
        }
        add(MADE, 1);
        add(MADE_BYTES, size);
        Some(Block { buffer, data: data as usize, size })
    }
}

fn release(block: Block) {
    add(RELEASED, 1);
    add(RELEASED_BYTES, block.size);
    crate::host::retire(block.buffer);
}

pub(crate) struct Kept {
    case: Case,
    buffer: ID3D12Resource,
    data: usize,
    size: u64,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    in_air: Mutex<VecDeque<u64>>,
    ran_sent: AtomicU64,
    #[cfg(feature = "diagnostics")]
    checked: AtomicU64,
}

struct ItemBlock {
    block: Block,
    visibility: Option<Arc<super::item::Visibility>>,
    source: super::source::Source,
    subresource: u32,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    rows: u32,
}

#[derive(Default)]
struct Kepts {
    by_resource: HashMap<usize, Arc<Kept>>,
    #[cfg(feature = "diagnostics")]
    by_data: HashMap<usize, Arc<Kept>>,
    first: Vec<(Arc<Kept>, Arc<HostTexture>)>,
    items: HashMap<usize, ItemBlock>,
}

static KEPT: LazyLock<RwLock<Kepts>> = LazyLock::new(RwLock::default);

fn kept() -> std::sync::RwLockReadGuard<'static, Kepts> {
    KEPT.read().unwrap_or_else(|e| e.into_inner())
}

fn kept_mut() -> std::sync::RwLockWriteGuard<'static, Kepts> {
    KEPT.write().unwrap_or_else(|e| e.into_inner())
}

const ASKED: usize = 0;
const AGAIN: usize = ASKED + CASES;
const MADE_BY: usize = AGAIN + 1;
const MADE_BYTES_BY: usize = MADE_BY + CASES;
const MADE: usize = MADE_BYTES_BY + CASES;
const MADE_BYTES: usize = MADE + 1;
const RELEASED: usize = MADE + 2;
const RELEASED_BYTES: usize = MADE + 3;
const REFUSED: usize = MADE + 4;
const PITCH_DIFFERS: usize = MADE + 5;
const MORE_PARTS: usize = PITCH_DIFFERS + CASES;
const ITEM_PITCH: usize = MORE_PARTS + CASES;
const COPIES_BY: usize = ITEM_PITCH + 1;
const COPY_BYTES_BY: usize = COPIES_BY + CASES;
const FIRST_COPIES: usize = COPY_BYTES_BY + CASES;
const RAN: usize = FIRST_COPIES + 1;
const LATENCY_FRAMES: usize = FIRST_COPIES + 2;
const LATENCY_MOST: usize = FIRST_COPIES + 3;
const NOT_RECORDED: usize = FIRST_COPIES + 4;
const ITEMS: usize = FIRST_COPIES + 5;
const ITEM_COPIES: usize = FIRST_COPIES + 6;
const ITEM_NOT_COPIED: usize = FIRST_COPIES + 7;
const ITEMS_FREED: usize = FIRST_COPIES + 8;
#[cfg(feature = "diagnostics")]
const READS_BY: usize = FIRST_COPIES + 9;
#[cfg(feature = "diagnostics")]
const READ_BEFORE_ANY: usize = READS_BY + CASES;
#[cfg(feature = "diagnostics")]
const READ_LATE: usize = READ_BEFORE_ANY + CASES;
#[cfg(feature = "diagnostics")]
const READ_NO_BUFFER: usize = READ_LATE + CASES;
#[cfg(feature = "diagnostics")]
const N: usize = READ_NO_BUFFER + 1;
#[cfg(not(feature = "diagnostics"))]
const N: usize = FIRST_COPIES + 9;

static EVER: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

fn add(i: usize, n: u64) {
    EVER[i].fetch_add(n, Relaxed);
}

pub fn texture_buffer(resource: usize, case: Case) -> Result<usize, &'static str> {
    add(ASKED + case as usize, 1);
    if let Some(k) = kept().by_resource.get(&resource) {
        add(AGAIN, 1);
        return Ok(k.data);
    }
    let made = make_kept(resource, case);
    if made.is_err() {
        add(REFUSED, 1);
    }
    made
}

fn make_kept(resource: usize, case: Case) -> Result<usize, &'static str> {
    let this = resource as crate::device::object::This;
    if !crate::textures::resource::is_resource(this) {
        return Err("the texture's resource object is not one of the layer's");
    }
    let Some((_, desc)) = crate::textures::resource::texture_memory(this) else {
        return Err("the resource object is no texture, or one at a handle");
    };
    const DEPTH: u32 = 0x2;
    if desc.flags() & DEPTH != 0 || desc.samples() > 1 {
        return Err("a depth or multisampled texture");
    }
    let before = crate::textures::resource::host_copy_made(this);
    let Some(copy) = before.clone().or_else(|| crate::textures::resource::host_copy(this)) else {
        return Err("no host copy of the texture");
    };
    let host = crate::host::host().ok_or("no host")?;
    let d = unsafe { copy.texture.GetDesc() };
    let parts = u32::from(d.MipLevels).max(1)
        * if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(d.DepthOrArraySize).max(1) };
    if parts > 1 {
        add(MORE_PARTS + case as usize, 1);
        once_by!(
            case,
            ?case,
            ?desc,
            parts,
            "a texture the card writes and the CPU reads has more than one subresource: its first alone is copied"
        );
    }
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut rows = 0u32;
    let mut total = 0u64;
    unsafe {
        host.device.GetCopyableFootprints(
            &d,
            0,
            1,
            0,
            Some(&raw mut footprint),
            Some(&raw mut rows),
            None,
            Some(&raw mut total),
        )
    };
    if total == 0 || total == u64::MAX {
        return Err("no copyable footprint");
    }
    let total = total.max(
        u64::from(footprint.Footprint.RowPitch) * u64::from(rows) * u64::from(footprint.Footprint.Depth.max(1)),
    );
    let console = crate::textures::resource::texture_layout(&desc).and_then(|texture| {
        let plane = texture.planes.first()?;
        let mip = plane.layout.mips.first()?;
        Some((plane.layout.desc.swizzle.0 == 0, u64::from(mip.pitch) * u64::from(plane.layout.desc.element_bytes)))
    });
    if console != Some((true, u64::from(footprint.Footprint.RowPitch))) {
        add(PITCH_DIFFERS + case as usize, 1);
        once_by!(
            case,
            ?case,
            ?desc,
            ?console,
            buffer = footprint.Footprint.RowPitch,
            "a texture the card writes and the CPU reads is not in the plain layout with rows at its buffer's pitch \
             (console: plain, row pitch): its readers find texels elsewhere than the console's"
        );
    }
    let block = Block::make(total).ok_or("no read-back buffer")?;
    let k = Arc::new(Kept {
        case,
        buffer: block.buffer,
        data: block.data,
        size: block.size,
        footprint,
        in_air: Mutex::default(),
        ran_sent: AtomicU64::new(0),
        #[cfg(feature = "diagnostics")]
        checked: AtomicU64::new(0),
    });
    let data = k.data;
    {
        let mut kepts = kept_mut();
        if let Some(other) = kepts.by_resource.get(&resource) {
            let data = other.data;
            drop(kepts);
            release(Block { buffer: k.buffer.clone(), data: k.data, size: k.size });
            return Ok(data);
        }
        kepts.by_resource.insert(resource, k.clone());
        #[cfg(feature = "diagnostics")]
        kepts.by_data.insert(data, k.clone());
        if before.is_some() {
            kepts.first.push((k.clone(), copy));
        }
    }
    add(MADE_BY + case as usize, 1);
    add(MADE_BYTES_BY + case as usize, total);
    tracing::debug!(
        resource,
        ?case,
        ?desc,
        bytes = total,
        row_pitch = footprint.Footprint.RowPitch,
        "readback buffers: made for a texture the card writes and the CPU reads"
    );
    Ok(data)
}

pub(crate) fn forget(resource: usize) {
    if !kept().by_resource.contains_key(&resource) {
        return;
    }
    let k = {
        let mut kepts = kept_mut();
        let Some(k) = kepts.by_resource.remove(&resource) else {
            return;
        };
        #[cfg(feature = "diagnostics")]
        kepts.by_data.remove(&k.data);
        kepts.first.retain(|(f, _)| !Arc::ptr_eq(f, &k));
        k
    };
    release(Block { buffer: k.buffer.clone(), data: k.data, size: k.size });
}

pub(super) fn written(runs: &[&HostList]) -> Vec<(Arc<Kept>, Arc<HostTexture>)> {
    let mut work: Vec<(Arc<Kept>, Arc<HostTexture>)> = Vec::new();
    let any_first = {
        let kepts = kept();
        if kepts.by_resource.is_empty() {
            return work;
        }
        for run in runs {
            for (resource, copy) in run.wrote() {
                if let Some(k) = kepts.by_resource.get(&resource)
                    && !work.iter().any(|(w, _)| Arc::ptr_eq(w, k))
                {
                    work.push((k.clone(), copy));
                }
            }
        }
        !kepts.first.is_empty()
    };
    if any_first {
        let mut first = std::mem::take(&mut kept_mut().first);
        first.retain(|(f, _)| !work.iter().any(|(w, _)| Arc::ptr_eq(w, f)));
        add(FIRST_COPIES, first.len() as u64);
        work.extend(first);
    }
    work
}

pub(super) fn record(list: &ID3D12GraphicsCommandList, work: &[(Arc<Kept>, Arc<HostTexture>)]) {
    for (k, copy) in work {
        unsafe {
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&k.buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: k.footprint },
            };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&copy.texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
        }
    }
}

pub(super) fn sent(work: &[(Arc<Kept>, Arc<HostTexture>)], frame: u64) {
    for (k, _) in work {
        add(COPIES_BY + k.case as usize, 1);
        add(COPY_BYTES_BY + k.case as usize, k.size);
        k.in_air.lock().unwrap_or_else(|e| e.into_inner()).push_back(frame);
    }
}

pub(super) fn not_recorded(work: &[(Arc<Kept>, Arc<HostTexture>)]) {
    add(NOT_RECORDED, work.len() as u64);
    let mut kepts = kept_mut();
    for (k, copy) in work {
        if kepts.by_resource.values().any(|live| Arc::ptr_eq(live, k)) && !kepts.first.iter().any(|(f, _)| Arc::ptr_eq(f, k)) {
            kepts.first.push((k.clone(), copy.clone()));
        }
    }
}

pub(super) fn ran(k: &Kept, frame: u64) {
    k.in_air.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
    k.ran_sent.store(frame + 1, Relaxed);
    let waited = crate::submission::frame::current().saturating_sub(frame);
    add(RAN, 1);
    add(LATENCY_FRAMES, waited);
    EVER[LATENCY_MOST].fetch_max(waited, Relaxed);
}

pub struct ItemSource {
    source: super::source::Source,
    copy: Arc<HostTexture>,
}

pub fn item_source(resource: usize) -> Option<ItemSource> {
    let this = resource as crate::device::object::This;
    if !crate::textures::resource::is_resource(this) {
        return None;
    }
    let (_, desc) = crate::textures::resource::texture_memory(this)?;
    const DEPTH: u32 = 0x2;
    if desc.flags() & DEPTH == 0
        && desc.samples() <= 1
        && let Some((source, copy)) = super::source::Source::for_item(this)
    {
        return Some(ItemSource { source, copy });
    }
    if super::item::enabled() {
        tracing::info!(texture = %crate::textures::resource::shape(this), "readback item uses guest memory");
    }
    None
}

pub fn item_block(
    item: ItemSource,
    level: u32,
    slice: u32,
    pitch: u32,
    size: u32,
) -> Result<usize, &'static str> {
    let ItemSource { source, copy } = item;
    let host = crate::host::host().ok_or("no host")?;
    let d = unsafe { copy.texture.GetDesc() };
    let mips = u32::from(d.MipLevels).max(1);
    let subresource =
        if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { level } else { level + slice * mips };
    let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut rows = 0u32;
    let mut row_bytes = 0u64;
    unsafe {
        host.device.GetCopyableFootprints(
            &d, subresource, 1, 0, Some(&raw mut footprint), Some(&raw mut rows), Some(&raw mut row_bytes), None,
        )
    };
    if footprint.Footprint.RowPitch == 0 || rows == 0 {
        return Err("no copyable footprint of the item's level");
    }
    if pitch >= footprint.Footprint.RowPitch && pitch.is_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT) {
        footprint.Footprint.RowPitch = pitch;
    } else {
        add(ITEM_PITCH, 1);
        once!(pitch, host = footprint.Footprint.RowPitch, "a readback item's row pitch is not one the host's copy can write: its block's rows are at the host's");
    }
    let bytes = u64::from(footprint.Footprint.RowPitch) * u64::from(rows) * u64::from(footprint.Footprint.Depth.max(1));
    let block = Block::make(bytes.max(u64::from(size))).ok_or("no read-back buffer")?;
    let data = block.data;
    add(MADE_BY + Case::Item as usize, 1);
    add(MADE_BYTES_BY + Case::Item as usize, block.size);
    add(ITEMS, 1);
    let visibility = super::item::Visibility::new(&block.buffer, footprint.Footprint, rows, row_bytes);
    kept_mut().items.insert(data, ItemBlock { block, visibility, source, subresource, footprint, rows });
    Ok(data)
}

pub fn item_copy(list: usize, block: usize) -> bool {
    let found = kept().items.get(&block).map(|b| {
        (b.block.buffer.clone(), b.source.clone(), b.subresource, b.footprint, b.rows, b.visibility.clone())
    });
    let Some((buffer, source, subresource, footprint, rows, visibility)) = found else {
        return false;
    };
    if crate::submission::list::copy_into_block(
        list as crate::device::object::This,
        &source,
        subresource,
        &buffer,
        footprint,
        visibility.map(|v| v.record()),
    ) {
        add(ITEM_COPIES, 1);
        add(COPIES_BY + Case::Item as usize, 1);
        add(COPY_BYTES_BY + Case::Item as usize, u64::from(footprint.Footprint.RowPitch) * u64::from(rows));
    } else {
        add(ITEM_NOT_COPIED, 1);
        once!(subresource, "a readback item's copy into its block was not recorded");
    }
    true
}

pub(super) fn item_visibility(data: usize) -> Option<(Arc<super::item::Visibility>, u64)> {
    let items = kept();
    let item = items.items.get(&data)?;
    Some((item.visibility.clone()?, item.block.size))
}

pub fn item_free(block: usize) -> bool {
    let Some(b) = kept_mut().items.remove(&block) else {
        return false;
    };
    add(ITEMS_FREED, 1);
    release(b.block);
    true
}

#[cfg(feature = "diagnostics")]
pub(super) fn judge_read(address: usize) {
    if address == 0 {
        return;
    }
    let Some(k) = kept().by_data.get(&address).cloned() else {
        add(READ_NO_BUFFER, 1);
        return;
    };
    let frame = crate::submission::frame::current();
    if k.checked.swap(frame + 1, Relaxed) == frame + 1 {
        return;
    }
    let case = k.case as usize;
    add(READS_BY + case, 1);
    if k.ran_sent.load(Relaxed) == 0 {
        add(READ_BEFORE_ANY + case, 1);
    }
    let oldest = k.in_air.lock().unwrap_or_else(|e| e.into_inner()).front().copied();
    if oldest.is_some_and(|sent| frame >= sent + 2) {
        add(READ_LATE + case, 1);
    }
}

#[cfg(feature = "diagnostics")]
pub(super) fn report(frames: f64) {
    static LAST: Mutex<[u64; N]> = Mutex::new([0; N]);
    let ever: [u64; N] = std::array::from_fn(|i| EVER[i].load(Relaxed));
    let d: [u64; N] = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::array::from_fn(|i| ever[i] - last[i]);
        *last = ever;
        d
    };
    let per = |i: usize| d[i] as f64 / frames;
    let mb = |i: usize| d[i] as f64 / 1e6 / frames;
    let (now, now_bytes, by_case) = {
        let kepts = kept();
        let mut by_case = [0u64; CASES];
        for k in kepts.by_resource.values() {
            by_case[k.case as usize] += 1;
        }
        by_case[Case::Item as usize] = kepts.items.len() as u64;
        let bytes = kepts.by_resource.values().map(|k| k.size).sum::<u64>()
            + kepts.items.values().map(|b| b.block.size).sum::<u64>();
        (by_case.iter().sum::<u64>(), bytes, by_case)
    };
    let sum = |at: usize| (0..CASES).map(|c| ever[at + c]).sum::<u64>();
    tracing::debug!(
        "  readback buffers of textures the card writes and the CPU reads: now {now} ({:.2} MB): region maps {}, query \
         targets {}, water set targets {}, item blocks {}, read-Mapped textures {}; made since the start {} ({:.2} MB): \
         region maps {}, query targets {}, water set targets {}, item blocks {}, read-Mapped textures {}; released {} \
         ({:.2} MB); asked again {}, refused {}; asked by region views {}, the query step {}, water targets {}, read \
         Maps {}; premises: rows at another pitch than the console's {} (of read-Mapped textures {}), more than one \
         subresource {} (of read-Mapped textures {}), an item's pitch the host cannot write {}",
        now_bytes as f64 / 1e6,
        by_case[0],
        by_case[1],
        by_case[2],
        by_case[3],
        by_case[4],
        ever[MADE],
        ever[MADE_BYTES] as f64 / 1e6,
        ever[MADE_BY],
        ever[MADE_BY + 1],
        ever[MADE_BY + 2],
        ever[MADE_BY + 3],
        ever[MADE_BY + 4],
        ever[RELEASED],
        ever[RELEASED_BYTES] as f64 / 1e6,
        ever[AGAIN],
        ever[REFUSED],
        ever[ASKED],
        ever[ASKED + 1],
        ever[ASKED + 2],
        ever[ASKED + 4],
        sum(PITCH_DIFFERS),
        ever[PITCH_DIFFERS + Case::ReadMap as usize],
        sum(MORE_PARTS),
        ever[MORE_PARTS + Case::ReadMap as usize],
        ever[ITEM_PITCH],
    );
    let ran = d[RAN];
    tracing::debug!(
        "  readback buffers' copies per frame: region maps {:.1} ({:.2} MB), query targets {:.1} ({:.2} MB), water \
         set targets {:.1} ({:.2} MB), read-Mapped textures {:.1} ({:.3} MB), item blocks in the title's lists {:.2} \
         ({:.2} MB); of them first copies at an ask {:.2}; not recorded (no list behind) {:.2}; run {:.1}, frames from \
         send to run mean {:.2} (most since the start {}); items given a block since the start {}, their copies {}, \
         not recorded {}, freed {}",
        per(COPIES_BY),
        mb(COPY_BYTES_BY),
        per(COPIES_BY + 1),
        mb(COPY_BYTES_BY + 1),
        per(COPIES_BY + 2),
        mb(COPY_BYTES_BY + 2),
        per(COPIES_BY + 4),
        mb(COPY_BYTES_BY + 4),
        per(COPIES_BY + 3),
        mb(COPY_BYTES_BY + 3),
        per(FIRST_COPIES),
        per(NOT_RECORDED),
        per(RAN),
        if ran > 0 { d[LATENCY_FRAMES] as f64 / ran as f64 } else { 0.0 },
        ever[LATENCY_MOST],
        ever[ITEMS],
        ever[ITEM_COPIES],
        ever[ITEM_NOT_COPIED],
        ever[ITEMS_FREED],
    );
    tracing::debug!(
        "  readback buffers' reads checked per frame (the water samplers, the query step \
         and the read Maps; once a frame per buffer): region maps {:.1}, water set targets {:.1}, query targets \
         {:.1}, read-Mapped textures {:.1}; of them before any copy had run {:.2} / {:.2} / {:.2} / {:.2}, with a \
         copy sent two frames ago or more not yet run {:.2} / {:.2} / {:.2} / {:.2}; reads at no buffer {:.2}; \
         since the start before any copy {} / {} / {} / {}, with a late copy {} / {} / {} / {}",
        per(READS_BY),
        per(READS_BY + 2),
        per(READS_BY + 1),
        per(READS_BY + 4),
        per(READ_BEFORE_ANY),
        per(READ_BEFORE_ANY + 2),
        per(READ_BEFORE_ANY + 1),
        per(READ_BEFORE_ANY + 4),
        per(READ_LATE),
        per(READ_LATE + 2),
        per(READ_LATE + 1),
        per(READ_LATE + 4),
        per(READ_NO_BUFFER),
        ever[READ_BEFORE_ANY],
        ever[READ_BEFORE_ANY + 2],
        ever[READ_BEFORE_ANY + 1],
        ever[READ_BEFORE_ANY + 4],
        ever[READ_LATE],
        ever[READ_LATE + 2],
        ever[READ_LATE + 1],
        ever[READ_LATE + 4],
    );
}
