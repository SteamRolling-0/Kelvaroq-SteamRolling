// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::{HostList, host};
use crate::device::object::This;

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

pub(crate) struct Through {
    pub(crate) buffer: ID3D12Resource,
    pub(crate) parts: Vec<(
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    )>,
}

const ALIAS_PARTS: u32 = 54;

unsafe impl Send for Through {}
unsafe impl Sync for Through {}

static THROUGH: Mutex<Option<HashMap<usize, Arc<Through>>>> = Mutex::new(None);

fn parts_of(d: &D3D12_RESOURCE_DESC) -> u32 {
    let layers = if d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D {
        1
    } else {
        u32::from(d.DepthOrArraySize)
    };
    u32::from(d.MipLevels) * layers
}

pub(crate) fn copies_whole(d: &D3D12_RESOURCE_DESC) -> bool {
    (1..=ALIAS_PARTS).contains(&parts_of(d))
}

pub(crate) fn footprints(
    device: &ID3D12Device,
    from: &D3D12_RESOURCE_DESC,
    to: &D3D12_RESOURCE_DESC,
) -> Option<(Vec<(D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>, u64)> {
    let parts = parts_of(from);
    if parts == 0 || parts > ALIAS_PARTS || parts != parts_of(to) {
        return None;
    }
    let mut rows = [(); 2].map(|()| vec![D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); parts as usize]);
    let mut bytes = [0u64; 2];
    unsafe {
        device.GetCopyableFootprints(from, 0, parts, 0, Some(rows[0].as_mut_ptr()), None, None, Some(&mut bytes[0]));
        device.GetCopyableFootprints(to, 0, parts, 0, Some(rows[1].as_mut_ptr()), None, None, Some(&mut bytes[1]));
    }
    let alike = rows[0].iter().zip(&rows[1]).all(|(a, b)| {
        let (fa, fb) = (a.Footprint, b.Footprint);
        a.Offset == b.Offset && (fa.Width, fa.Height, fa.Depth, fa.RowPitch) == (fb.Width, fb.Height, fb.Depth, fb.RowPitch)
    });
    if bytes[0] == 0 || bytes[0] != bytes[1] || !alike {
        return None;
    }
    let [of_from, of_to] = rows;
    Some((of_from.into_iter().zip(of_to).collect(), bytes[0]))
}

fn through_for(key: usize, from: &ID3D12Resource, to: &ID3D12Resource) -> Option<Arc<Through>> {
    let host = host()?;
    let mut map = THROUGH.lock().unwrap_or_else(|e| e.into_inner());
    let map = map.get_or_insert_with(HashMap::new);
    if let Some(through) = map.get(&key) {
        return Some(through.clone());
    }
    let (of_from, of_to) = unsafe { (from.GetDesc(), to.GetDesc()) };
    let (parts, bytes) = footprints(&host.device, &of_from, &of_to)?;
    let buffer = host.uav_buffer(crate::memory::host_pools::Pool::Textures, bytes)?;
    crate::host::name(&buffer, || {
        format!("alias copy {}x{} f{} to f{}", of_from.Width, of_from.Height, of_from.Format.0, of_to.Format.0)
    });
    tracing::debug!(
        texture = format_args!("{key:#x}"),
        width = of_from.Width,
        height = of_from.Height,
        parts = parts.len(),
        written_as = of_from.Format.0,
        read_as = of_to.Format.0,
        "alias copies: a texture read through another format or layout than the one the host writes is brought up to \
         date by a copy on the host"
    );
    let through = Arc::new(Through { buffer, parts });
    map.insert(key, through.clone());
    Some(through)
}

pub(crate) fn record_through(
    list: &ID3D12GraphicsCommandList,
    from: &ID3D12Resource,
    to: &ID3D12Resource,
    through: &Through,
    layouts: [Option<&[u32]>; 2],
) {
    use crate::submission::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, around, layout_permits, record_textures};
    let (mut there, mut back) = (Vec::new(), Vec::new());
    for ((texture, access), layouts) in [(from, ACCESS_COPY_SOURCE), (to, ACCESS_COPY_DEST)].into_iter().zip(layouts) {
        for (index, &layout) in layouts.unwrap_or_default().iter().enumerate() {
            if !layout_permits(layout, access) {
                let [into, out] = around(texture, [index as u32, 0, 0, 0, 0, 0], layout, access);
                there.push(into);
                back.push(out);
            }
        }
    }
    let part = |texture: &ID3D12Resource, index: usize| D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            SubresourceIndex: index as u32,
        },
    };
    let rows = |row: &D3D12_PLACED_SUBRESOURCE_FOOTPRINT| D3D12_TEXTURE_COPY_LOCATION {
        pResource: unsafe { std::mem::transmute_copy(&through.buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: *row,
        },
    };
    let (common, read, written) = (
        D3D12_RESOURCE_STATE_COMMON,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
        D3D12_RESOURCE_STATE_COPY_DEST,
    );
    record_textures(list, &there);
    unsafe {
        list.ResourceBarrier(&[crate::host::transition(&through.buffer, common, written)]);
        for (index, (of_written, _)) in through.parts.iter().enumerate() {
            list.CopyTextureRegion(&rows(of_written), 0, 0, 0, &part(from, index), None);
        }
        list.ResourceBarrier(&[crate::host::transition(&through.buffer, written, read)]);
        for (index, (_, of_read)) in through.parts.iter().enumerate() {
            list.CopyTextureRegion(&part(to, index), 0, 0, 0, &rows(of_read), None);
        }
        list.ResourceBarrier(&[crate::host::transition(&through.buffer, read, common)]);
    }
    record_textures(list, &back);
}

pub(crate) fn alias(list: &HostList, placed: This, source: This) -> bool {
    const COPY_DEST: u32 = 0x400;
    const COPY_SOURCE: u32 = 0x800;
    let (Some(to), Some(from)) = (
        crate::textures::resource::host_resource(placed),
        crate::textures::resource::host_resource(source),
    ) else {
        return false;
    };
    let _native = list.list.native_section();
    let Some(through) = through_for(placed as usize, from, to) else {
        return false;
    };
    let first = list.first_use(placed as usize);
    let written = crate::memory::alias_pool::rules::touching(crate::memory::alias_pool::rules::Touch::Read, || crate::textures::resource::host_side(source))
        .is_some_and(|(copy, _)| list.uses(source, &copy, COPY_SOURCE));
    if !first && !written {
        return true;
    }
    crate::submission::list::uses(list, placed, COPY_DEST);
    crate::textures::views::format::add(crate::textures::views::format::N::Copies, 1);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("alias copy of {source:?} into {placed:?}"));
    #[cfg(feature = "diagnostics")]
    if crate::host::timing_run()
        && let Some(key) = crate::diag::copy_counts::where_wanted("alias copy")
    {
        let side = |t: &ID3D12Resource| {
            let d = unsafe { t.GetDesc() };
            format!(
                "{}x{}x{} mips {} f{} {}",
                d.Width,
                d.Height,
                d.DepthOrArraySize,
                d.MipLevels,
                d.Format.0,
                crate::host::heap_kind(t)
            )
        };
        let bytes = unsafe { through.buffer.GetDesc() }.Width;
        crate::diag::copy_counts::where_note(
            key,
            format!(
                "from {source:?} ({}) through a buffer of {bytes:#x} bytes ({}) into {placed:?} ({}): two texture copies \
                 of {} parts, {}",
                side(from),
                crate::host::heap_kind(&through.buffer),
                side(to),
                through.parts.len(),
                if first { "the list's first read of the view" } else { "the source was used another way since the last copy" }
            ),
        );
    }
    record_through(&list.list, from, to, &through, [None, None]);
    list.keep(&through.buffer);
    true
}

pub(crate) fn read_through(list: &HostList, reader: This, writer: This) -> bool {
    use crate::submission::barriers::LAYOUT_UNDEFINED;
    const COPY_DEST: u32 = 0x400;
    const COPY_SOURCE: u32 = 0x800;
    let (Some((to, _)), Some((from, _))) =
        (crate::textures::resource::host_side(reader), crate::textures::resource::made_side(writer))
    else {
        return false;
    };
    let _native = list.list.native_section();
    let Some(through) = through_for(reader as usize, &from.texture, &to.texture) else {
        return false;
    };
    let first = list.first_use(reader as usize | 1);
    let written = list.uses(writer, &from, COPY_SOURCE);
    if !first && !written {
        return true;
    }
    let parts = through.parts.len() as u32;
    let from_layouts: Vec<u32> = (0..parts).map(|i| list.layout_here(&from, i)).collect();
    let to_layouts: Vec<u32> = (0..parts).map(|i| list.layout_here(&to, i)).collect();
    if from_layouts.iter().chain(&to_layouts).any(|&l| l == LAYOUT_UNDEFINED) {
        return true;
    }
    list.uses(reader, &to, COPY_DEST);
    READ_THROUGH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("read-through copy of {writer:?} into {reader:?}"));
    record_through(&list.list, &from.texture, &to.texture, &through, [Some(from_layouts.as_slice()), Some(to_layouts.as_slice())]);
    list.keep(&through.buffer);
    true
}

pub(crate) static READ_THROUGH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn host_written(resource: This) {
    crate::textures::resource::stop_reading_through(resource);
    let new = crate::textures::resource::note_host_written(resource);
    if new && let Some((at, desc)) = crate::textures::resource::texture_memory(resource) {
        let words = unsafe { std::ptr::from_ref(&desc).cast::<[u32; 14]>().read_unaligned() };
        let bytes = crate::textures::resource::placed_bytes(&words).unwrap_or(0);
        if !at.is_null() && bytes > 0 {
            HOST_WRITTEN_AT
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(at as u64, (bytes, words[4], words[6], words[7], words[8], resource as usize));
        }
    }
}

static HOST_WRITTEN_AT: Mutex<std::collections::BTreeMap<u64, (u64, u32, u32, u32, u32, usize)>> =
    Mutex::new(std::collections::BTreeMap::new());

pub(crate) fn placed_in_host_written(address: u64, desc: &[u32; 14]) {
    let hit = {
        let map = HOST_WRITTEN_AT.lock().unwrap_or_else(|e| e.into_inner());
        map.range(..=address)
            .next_back()
            .filter(|(at, d)| address < **at + d.0)
            .map(|(at, d)| (*at, *d))
    };
    if let Some((at, (bytes, width, height, layers_levels, format, _))) = hit {
        static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 200 {
            tracing::debug!(
                view_address = format_args!("{address:#x}"),
                view_offset = address - at,
                view_width = desc[4],
                view_height = desc[6],
                view_layers_levels = format_args!("{:#x}", desc[7]),
                view_format = desc[8],
                copied_address = format_args!("{at:#x}"),
                copied_bytes = bytes,
                copied_width = width,
                copied_height = height,
                copied_layers_levels = format_args!("{layers_levels:#x}"),
                copied_format = format,
                "placed textures: a view lies in the memory of a texture the host copied into: its own host copy holds none of what the copy wrote (the first 200)"
            );
        }
    }
}

pub(crate) fn host_wrote(resource: usize) -> bool {
    crate::textures::resource::host_wrote(resource as This)
}

pub(crate) fn forget(resource: usize) {
    HOST_WRITTEN_AT.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, d| d.5 != resource);
    let mut through = THROUGH.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(through) = through.as_mut() {
        through.remove(&resource);
    }
}

#[cfg(feature = "diagnostics")]
static UNFED: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

#[cfg(feature = "diagnostics")]
pub(crate) fn used(resource: This) {
    if crate::textures::events::serves(resource) || crate::textures::resource::host_wrote(resource) {
        return;
    }
    for n in &UNFED {
        n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let Some((memory, desc)) = crate::textures::resource::texture_memory(resource) else { return };
    let (width, height, slices, levels, format) = desc.brief();
    let shape = format!("{width}x{height}x{slices}, {levels} levels, format {format}");
    {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() >= 64 || seen.contains(&shape) {
            return;
        }
        seen.push(shape.clone());
    }
    tracing::debug!(
        frame = crate::submission::frame::current(),
        address = format_args!("{:#x}", memory as usize),
        texture = %crate::textures::resource::describe_at(memory as u64, Some(resource)),
        "a texture used before any statement of the title's or copy on the card reached it, of a description not \
         named yet: {shape}"
    );
}

#[cfg(feature = "diagnostics")]
pub(crate) fn unfed_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    tracing::debug!(
        "  textures used before any statement of the title's or copy on the card reached them (a table's read, a \
         copy's source, the upscaler's input; their host copies hold zeros) per frame: {:.2}, since the start {}",
        UNFED[0].swap(0, Relaxed) as f64 / frames,
        UNFED[1].load(Relaxed),
    );
}

#[cfg(feature = "diagnostics")]
pub(crate) fn title_written(texture: &ID3D12Resource) -> bool {
    const TARGET_DEPTH_UNORDERED: i32 = 0x7;
    unsafe { texture.GetDesc() }.Flags.0 & TARGET_DEPTH_UNORDERED == 0
}

pub(crate) struct Part {
    pub(crate) mip: u32,
    pub(crate) slice: u32,
    pub(crate) footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    pub(crate) rows: u32,
}

pub(crate) fn detile_into(layout: &kelvaroq_formats::texture::Layout, tiled: &[u8], data: *mut u8, parts: &[Part]) -> bool {
    let _zone = kelvaroq_tracy::zone!("texture: detile");
    for p in parts {
        let f = p.footprint.Footprint;
        let pitch = f.RowPitch as usize;
        let len = pitch * p.rows as usize * f.Depth as usize;
        let linear = unsafe { std::slice::from_raw_parts_mut(data.add(p.footprint.Offset as usize), len) };
        if let Err(e) = layout.detile(tiled, p.mip, p.slice, linear, pitch, pitch * p.rows as usize) {
            once!(?e, mip = p.mip, slice = p.slice, desc = ?layout.desc, "texture of a title event not detiled");
            return false;
        }
    }
    true
}

pub(crate) fn committed(at: *const u8, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let (there, of) = readable(at as usize, len, true);
    there == of
}

fn readable(at: usize, len: usize, all: bool) -> (usize, usize) {
    use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const KERNEL_PAGE: usize = 4096;
    let (first, last) = (at / KERNEL_PAGE, at.saturating_add(len - 1) / KERNEL_PAGE);
    let of = last - first + 1;
    let mut there = 0;
    let mut info: [PSAPI_WORKING_SET_EX_INFORMATION; 256] = unsafe { std::mem::zeroed() };
    let mut page = first;
    while page <= last {
        let n = (last - page + 1).min(info.len());
        for (i, entry) in info[..n].iter_mut().enumerate() {
            entry.VirtualAddress = ((page + i) * KERNEL_PAGE) as *mut _;
        }
        let asked = unsafe {
            K32QueryWorkingSetEx(
                GetCurrentProcess(),
                info.as_mut_ptr().cast(),
                (n * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32,
            )
        } != 0;
        for (i, entry) in info[..n].iter().enumerate() {
            let valid = asked && unsafe { entry.VirtualAttributes.Flags } & 1 != 0;
            let mut byte = [0u8];
            if valid || crate::host::read_into(((page + i) * KERNEL_PAGE) as *const u8, &mut byte) {
                there += 1;
            } else if all {
                return (there, of);
            }
        }
        page += n;
    }
    (there, of)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn mapped_bytes(at: *const u8, len: usize) -> u64 {
    use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if len == 0 {
        return 0;
    }
    let start = at as usize;
    let end = start.saturating_add(len);
    if !committed(at, 1) && !committed((end - 1) as *const u8, 1) {
        return 0;
    }
    const BLOCK: usize = 64 << 10;
    const KERNEL_PAGE: usize = 4096;
    let last_byte = start.saturating_add(len - 1);
    let (first, last) = (start / BLOCK, last_byte / BLOCK);
    let mut info: [PSAPI_WORKING_SET_EX_INFORMATION; 256] = unsafe { std::mem::zeroed() };
    let mut there = 0u64;
    let mut block = first;
    while block <= last {
        let n = (last - block + 1).min(info.len());
        for (i, entry) in info[..n].iter_mut().enumerate() {
            let lo = ((block + i) * BLOCK).max(start);
            entry.VirtualAddress = (lo & !(KERNEL_PAGE - 1)) as *mut _;
        }
        let asked = unsafe {
            K32QueryWorkingSetEx(
                GetCurrentProcess(),
                info.as_mut_ptr().cast(),
                (n * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32,
            )
        } != 0;
        for (i, entry) in info[..n].iter().enumerate() {
            let base = (block + i) * BLOCK;
            let lo = base.max(start);
            let hi = base.saturating_add(BLOCK).min(end);
            let probe = (lo & !(KERNEL_PAGE - 1)) as *const u8;
            let valid = asked && unsafe { entry.VirtualAttributes.Flags } & 1 != 0;
            let mut byte = [0u8];
            if valid || crate::host::read_into(probe, &mut byte) {
                there += (hi - lo) as u64;
            }
        }
        block += n;
    }
    there
}
