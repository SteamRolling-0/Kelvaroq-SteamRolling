// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::{
    D3D12_BARRIER_GROUP, D3D12_BARRIER_GROUP_0, D3D12_BARRIER_TYPE_GLOBAL, D3D12_BARRIER_TYPE_TEXTURE,
    D3D12_GLOBAL_BARRIER, D3D12_TEXTURE_BARRIER, ID3D12GraphicsCommandList, ID3D12GraphicsCommandList7, ID3D12Resource,
};
use windows::core::Interface;

use crate::host::HostList;
use crate::host::vendor_profile::{self, Lever};

pub(crate) mod card_copy;
mod discard;
pub(crate) mod twin_scope;

pub(crate) const SYNC_NONE: u32 = 0;
pub(crate) const SYNC_ALL: u32 = 0x1;
pub(crate) const SYNC_VERTEX_SHADING: u32 = 0x8;
const SYNC_DEPTH_STENCIL: u32 = 0x20;
pub(crate) const SYNC_COMPUTE_SHADING: u32 = 0x80;
pub(crate) const SYNC_COPY: u32 = 0x200;
pub(crate) const SYNC_EXECUTE_INDIRECT: u32 = 0x800;
pub(crate) const SYNC_ALL_SHADING: u32 = 0x1000;
pub(crate) const ACCESS_COMMON: u32 = 0;
pub(crate) const ACCESS_UNORDERED_ACCESS: u32 = 0x10;
const ACCESS_DEPTH_STENCIL_WRITE: u32 = 0x20;
pub(crate) const ACCESS_SHADER_RESOURCE: u32 = 0x80;
pub(crate) const ACCESS_INDIRECT_ARGUMENT: u32 = 0x200;
pub(crate) const ACCESS_COPY_DEST: u32 = 0x400;
pub(crate) const ACCESS_COPY_SOURCE: u32 = 0x800;
pub(crate) const ACCESS_NO_ACCESS: u32 = 0x8000_0000;
pub(crate) const LAYOUT_UNDEFINED: u32 = u32::MAX;
pub(crate) const LAYOUT_COMMON: u32 = 0;
const LAYOUT_GENERIC_READ: u32 = 1;
pub(crate) const LAYOUT_RENDER_TARGET: u32 = 2;
pub(crate) const LAYOUT_UNORDERED_ACCESS: u32 = 3;
const LAYOUT_DEPTH_STENCIL_WRITE: u32 = 4;
const LAYOUT_DEPTH_STENCIL_READ: u32 = 5;
const LAYOUT_SHADER_RESOURCE: u32 = 6;
pub(crate) const LAYOUT_COPY_SOURCE: u32 = 7;
pub(crate) const LAYOUT_COPY_DEST: u32 = 8;
const LAYOUT_RESOLVE_SOURCE: u32 = 9;
const LAYOUT_RESOLVE_DEST: u32 = 10;
const LAYOUT_SHADING_RATE_SOURCE: u32 = 11;
const LAYOUT_DIRECT_GENERIC_READ: u32 = 19;
const LAYOUT_DISPLAYED: u32 = 31;

const GUEST_SYNC_BITS: u32 = 0x1 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000;
const GUEST_ACCESS_BITS: u32 =
    0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000 | 0x2000 | 0x10000;

const LAYOUT_ACCESS_SETS: [u32; 5] = [0x80 | 0x400 | 0x800 | 0x10, 0x80 | 0x800 | 0x40 | 0x2000 | 0x10000, 0x8, 0x20 | 0x40, 0x1000];

const GROUP_LIMIT: u32 = 256;
const ENTRY_LIMIT: u32 = 1024;

const KIND_TEXTURE: u32 = 1;
const KIND_BUFFER: u32 = 2;

#[repr(C)]
struct GuestGroup {
    kind: u32,
    count: u32,
    records: *const u8,
}

#[repr(C)]
struct GuestBufferBarrier {
    sync: [u32; 2],
    access: [u32; 2],
    resource: usize,
    offset: u64,
    size: u64,
}

#[repr(C)]
struct GuestTextureBarrier {
    sync: [u32; 2],
    access: [u32; 2],
    layout: [u32; 2],
    resource: usize,
    sub: [u32; 6],
    flags: u32,
    _pad: u32,
}
const ALL_SUBRESOURCES: u32 = u32::MAX;
const _: () = assert!(size_of::<GuestGroup>() == 16);
const _: () = assert!(size_of::<GuestBufferBarrier>() == 40);
const _: () = assert!(size_of::<GuestTextureBarrier>() == 64);
const _: () = assert!(size_of::<GlobalBarrier>() == size_of::<D3D12_GLOBAL_BARRIER>());
const _: () = assert!(size_of::<TextureBarrier>() == size_of::<D3D12_TEXTURE_BARRIER>());
const _: () = assert!(size_of::<TextureBarrier>() == size_of::<GuestTextureBarrier>());

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct TextureBarrier {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
    pub(crate) layout: [u32; 2],
    pub(crate) resource: *mut core::ffi::c_void,
    pub(crate) sub: [u32; 6],
    pub(crate) flags: u32,
}

pub(crate) const WHOLE: [u32; 6] = [ALL_SUBRESOURCES, 0, 0, 0, 0, 0];

fn is_write_layout(layout: u32) -> bool {
    matches!(layout, 2 | 3 | 4 | 8 | 10 | 20 | 23)
}

fn translate_side(layout: u32, access: u32, sync: u32, depth_unordered: bool) -> (u32, u32, u32) {
    let with_copy = |sync: u32| if sync & SYNC_ALL != 0 || sync == SYNC_NONE { sync } else { sync | SYNC_COPY };
    match layout {
        LAYOUT_DISPLAYED => (LAYOUT_COMMON, ACCESS_COMMON, SYNC_ALL),
        LAYOUT_UNORDERED_ACCESS if depth_unordered => {
            if access == ACCESS_NO_ACCESS {
                (LAYOUT_COMMON, access, sync)
            } else {
                (LAYOUT_COMMON, ACCESS_COMMON, with_copy(sync))
            }
        }
        LAYOUT_SHADER_RESOURCE | LAYOUT_GENERIC_READ | LAYOUT_DIRECT_GENERIC_READ => {
            let layout = if layout == LAYOUT_SHADER_RESOURCE { LAYOUT_GENERIC_READ } else { layout };
            if access != ACCESS_NO_ACCESS && access & ACCESS_SHADER_RESOURCE != 0 {
                (layout, access | ACCESS_COPY_SOURCE, with_copy(sync))
            } else {
                (layout, access, sync)
            }
        }
        _ => (layout, access, sync),
    }
}

fn twin_read_after(after: (u32, u32, u32)) -> (u32, u32, u32) {
    let (layout, access, sync) = after;
    if layout != LAYOUT_COMMON || (sync != SYNC_NONE && access != ACCESS_NO_ACCESS) {
        return after;
    }
    let sync = if sync == SYNC_NONE {
        SYNC_COPY
    } else if sync & SYNC_ALL != 0 {
        sync
    } else {
        sync | SYNC_COPY
    };
    let access = if access == ACCESS_NO_ACCESS { ACCESS_COPY_SOURCE } else { access };
    (layout, access, sync)
}

fn twin_written_before(before: (u32, u32, u32)) -> (u32, u32, u32) {
    let (layout, access, sync) = before;
    if layout != LAYOUT_COMMON || (sync != SYNC_NONE && access != ACCESS_NO_ACCESS) {
        return before;
    }
    (layout, ACCESS_COMMON, SYNC_ALL)
}

pub(crate) fn made_in(layout: u32, depth_unordered: bool) -> u32 {
    match translate_side(layout, ACCESS_COMMON, SYNC_ALL, depth_unordered).0 {
        LAYOUT_UNDEFINED => LAYOUT_COMMON,
        layout => layout,
    }
}

pub(crate) fn state_layout(state: u32) -> u32 {
    match crate::host::texture_state(state) {
        0 => LAYOUT_COMMON,
        0x4 => LAYOUT_RENDER_TARGET,
        0x8 => LAYOUT_UNORDERED_ACCESS,
        0x10 => LAYOUT_DEPTH_STENCIL_WRITE,
        0x20 => LAYOUT_DEPTH_STENCIL_READ,
        0x40 | 0x80 | 0xc0 => LAYOUT_SHADER_RESOURCE,
        0x400 => LAYOUT_COPY_DEST,
        0x800 => LAYOUT_COPY_SOURCE,
        0x1000 => LAYOUT_RESOLVE_DEST,
        0x2000 => LAYOUT_RESOLVE_SOURCE,
        0x100_0000 => LAYOUT_SHADING_RATE_SOURCE,
        state if state & 0x20 != 0 => LAYOUT_DIRECT_GENERIC_READ,
        _ => LAYOUT_GENERIC_READ,
    }
}

pub(crate) fn layout_permits(layout: u32, access: u32) -> bool {
    match access {
        ACCESS_SHADER_RESOURCE => matches!(layout, 0 | 1 | 6 | 18 | 19 | 21),
        ACCESS_COPY_SOURCE => matches!(layout, 0 | 1 | 7 | 18 | 19 | 22),
        ACCESS_COPY_DEST => matches!(layout, 0 | 8 | 18 | 23),
        _ => false,
    }
}

pub(crate) fn bracket(texture: &crate::textures::resource::HostTexture, access: u32) -> (Vec<TextureBarrier>, Vec<TextureBarrier>) {
    let mut there = Vec::new();
    let mut back = Vec::new();
    bracket_into(texture, access, &mut there, &mut back);
    (there, back)
}

pub(crate) fn bracket_into(
    texture: &crate::textures::resource::HostTexture,
    access: u32,
    there: &mut Vec<TextureBarrier>,
    back: &mut Vec<TextureBarrier>,
) {
    if !bracket_into_on() && !there.is_empty() {
        let (to, from) = bracket(texture, access);
        there.extend(to);
        back.extend(from);
        return;
    }
    #[cfg(feature = "diagnostics")]
    let start = there.len();
    for (sub, layout) in texture.layouts() {
        if layout_permits(layout, access) {
            continue;
        }
        let [to, from] = around(&texture.texture, sub, layout, access);
        there.push(to);
        back.push(from);
    }
    #[cfg(feature = "diagnostics")]
    stats::add(stats::BRACKETED_RANGES, (there.len() - start) as u64);
}

fn bracket_into_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        bracket_into_of(
            std::env::var(Lever::BarrierBracketInto.switch())
                .ok()
                .as_deref(),
            vendor_profile::vendor(),
        )
    })
}

fn bracket_into_of(value: Option<&str>, vendor: u32) -> bool {
    vendor_profile::state(Lever::BarrierBracketInto, value, vendor) == Some(true)
}

pub(crate) fn around(texture: &ID3D12Resource, sub: [u32; 6], layout: u32, access: u32) -> [TextureBarrier; 2] {
    use windows::core::Interface;
    let (to, used) = match access {
        ACCESS_COPY_DEST => (LAYOUT_COPY_DEST, SYNC_COPY),
        ACCESS_SHADER_RESOURCE => (LAYOUT_SHADER_RESOURCE, SYNC_ALL_SHADING),
        _ => (LAYOUT_COPY_SOURCE, SYNC_COPY),
    };
    let resource = texture.as_raw();
    let (sync, held) = if layout == LAYOUT_UNDEFINED { (SYNC_NONE, ACCESS_NO_ACCESS) } else { (SYNC_ALL, ACCESS_COMMON) };
    [
        TextureBarrier { sync: [sync, used], access: [held, access], layout: [layout, to], resource, sub, flags: 0 },
        TextureBarrier { sync: [used, sync], access: [access, held], layout: [to, layout], resource, sub, flags: 0 },
    ]
}

#[cfg(feature = "diagnostics")]
pub(crate) fn read_first(texture: &ID3D12Resource, last: u32, depth: bool) -> Option<[TextureBarrier; 2]> {
    let layout = match last {
        0x4 => LAYOUT_RENDER_TARGET,
        0x8 if !depth => LAYOUT_UNORDERED_ACCESS,
        0x10 => LAYOUT_DEPTH_STENCIL_WRITE,
        _ => return None,
    };
    Some(around(texture, [0, 0, 0, 0, 0, 0], layout, ACCESS_COPY_SOURCE))
}

pub(crate) fn record_textures(list: &ID3D12GraphicsCommandList, barriers: &[TextureBarrier]) {
    if barriers.is_empty() {
        return;
    }
    match list.cast::<ID3D12GraphicsCommandList7>() {
        Ok(list7) => issue_barriers(&list7, &[], barriers),
        Err(e) => crate::host::fail(format_args!("a host list is no ID3D12GraphicsCommandList7 ({e})")),
    }
}

pub(crate) fn depth_written(texture: &crate::textures::resource::HostTexture) -> [TextureBarrier; 2] {
    use windows::core::Interface;
    let resource = texture.texture.as_raw();
    let (common, write) = (LAYOUT_COMMON, LAYOUT_DEPTH_STENCIL_WRITE);
    [
        TextureBarrier {
            sync: [SYNC_ALL, SYNC_DEPTH_STENCIL],
            access: [ACCESS_COMMON, ACCESS_DEPTH_STENCIL_WRITE],
            layout: [common, write],
            resource,
            sub: WHOLE,
            flags: 0,
        },
        TextureBarrier {
            sync: [SYNC_DEPTH_STENCIL, SYNC_ALL],
            access: [ACCESS_DEPTH_STENCIL_WRITE, ACCESS_COMMON],
            layout: [write, common],
            resource,
            sub: WHOLE,
            flags: 0,
        },
    ]
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct GlobalBarrier {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
}

pub(crate) const ORDER_ALL: GlobalBarrier = GlobalBarrier { sync: [SYNC_ALL, SYNC_ALL], access: [ACCESS_COMMON, ACCESS_COMMON] };

impl GlobalBarrier {
    pub(crate) fn orders_indirect(&self) -> bool {
        self.sync[1] & (SYNC_ALL | SYNC_EXECUTE_INDIRECT) != 0
            && (self.access[1] == ACCESS_COMMON || self.access[1] & ACCESS_INDIRECT_ARGUMENT != 0)
    }

    fn legal_as_global(&self) -> bool {
        let [before, after] = self.access;
        if before == ACCESS_COMMON || after == ACCESS_COMMON {
            return after == ACCESS_COMMON && before != ACCESS_NO_ACCESS;
        }
        if before == ACCESS_NO_ACCESS || after == ACCESS_NO_ACCESS {
            return false;
        }
        let textures = (before | after) & LAYOUT_ACCESS_SETS.iter().fold(0, |all, l| all | l);
        LAYOUT_ACCESS_SETS.iter().any(|layout| textures & !layout == 0)
    }

    fn guest_can_emit(&self) -> bool {
        let access = |a: u32| a == ACCESS_NO_ACCESS || a & !GUEST_ACCESS_BITS == 0;
        self.sync.iter().all(|&s| s & !GUEST_SYNC_BITS == 0) && self.access.iter().all(|&a| access(a))
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn text(&self) -> String {
        format!(
            "sync {}>{} access {}>{}",
            sync_label(self.sync[0]),
            sync_label(self.sync[1]),
            access_label(self.access[0]),
            access_label(self.access[1])
        )
    }
}

#[cfg(feature = "diagnostics")]
const SYNC_LABELS: [(u32, &str); 19] = [
    (0x1, "ALL"),
    (0x2, "DRAW"),
    (0x4, "INDEX_INPUT"),
    (0x8, "VERTEX_SHADING"),
    (0x10, "PIXEL_SHADING"),
    (0x20, "DEPTH_STENCIL"),
    (0x40, "RENDER_TARGET"),
    (0x80, "COMPUTE_SHADING"),
    (0x100, "RAYTRACING"),
    (0x200, "COPY"),
    (0x400, "RESOLVE"),
    (0x800, "EXECUTE_INDIRECT"),
    (0x1000, "ALL_SHADING"),
    (0x2000, "NON_PIXEL_SHADING"),
    (0x4000, "EMIT_RTAS_POSTBUILD_INFO"),
    (0x8000, "CLEAR_UAV"),
    (0x80_0000, "BUILD_RTAS"),
    (0x100_0000, "COPY_RTAS"),
    (0x8000_0000, "SPLIT"),
];

#[cfg(feature = "diagnostics")]
const ACCESS_LABELS: [(u32, &str); 18] = [
    (0x1, "VERTEX_BUFFER"),
    (0x2, "CONSTANT_BUFFER"),
    (0x4, "INDEX_BUFFER"),
    (0x8, "RENDER_TARGET"),
    (0x10, "UNORDERED_ACCESS"),
    (0x20, "DEPTH_STENCIL_WRITE"),
    (0x40, "DEPTH_STENCIL_READ"),
    (0x80, "SHADER_RESOURCE"),
    (0x100, "STREAM_OUTPUT"),
    (0x200, "INDIRECT_ARGUMENT"),
    (0x400, "COPY_DEST"),
    (0x800, "COPY_SOURCE"),
    (0x1000, "RESOLVE_DEST"),
    (0x2000, "RESOLVE_SOURCE"),
    (0x4000, "RTAS_READ"),
    (0x8000, "RTAS_WRITE"),
    (0x1_0000, "SHADING_RATE_SOURCE"),
    (0x8000_0000, "NO_ACCESS"),
];

#[cfg(feature = "diagnostics")]
fn join_bit_labels(value: u32, names: &[(u32, &str)], zero: &str) -> String {
    if value == 0 {
        return zero.to_owned();
    }
    let mut text = String::new();
    let mut left = value;
    for &(bit, name) in names {
        if value & bit != 0 {
            if !text.is_empty() {
                text.push('|');
            }
            text.push_str(name);
            left &= !bit;
        }
    }
    if left != 0 {
        if !text.is_empty() {
            text.push('|');
        }
        text.push_str(&format!("{left:#x}"));
    }
    text
}

#[cfg(feature = "diagnostics")]
fn sync_label(sync: u32) -> String {
    join_bit_labels(sync, &SYNC_LABELS, "NONE")
}

#[cfg(feature = "diagnostics")]
fn access_label(access: u32) -> String {
    join_bit_labels(access, &ACCESS_LABELS, "COMMON")
}

#[cfg(feature = "diagnostics")]
fn layout_label(layout: u32) -> String {
    if layout == u32::MAX { "UNDEFINED".to_owned() } else { layout.to_string() }
}

#[derive(Default)]
pub(crate) struct DecodedCall {
    pub(crate) kept: Vec<GlobalBarrier>,
    pub(crate) dropped: [u32; 2],
    pub(crate) orders_indirect: bool,
    widened: u32,
    any_access: u32,
    textures: Vec<TextureBarrier>,
    copies: Vec<std::sync::Arc<crate::textures::resource::HostTexture>>,
    says: Vec<(usize, bool)>,
    clears: Vec<(usize, discard::Target)>,
    candidates: Vec<crate::submission::keep_contents::Candidate>,
    twins: Vec<(bool, usize, std::sync::Arc<crate::textures::resource::Twin>, [u32; 6])>,
    discards: bool,
    refused: u32,
    #[cfg(feature = "diagnostics")]
    told: Vec<(usize, u32)>,
    #[cfg(feature = "diagnostics")]
    ranged_named: Vec<usize>,
}

pub(crate) fn undefined_entries(count: u32, groups: *const u8, out: &mut Vec<usize>) {
    if groups.is_null() || count > GROUP_LIMIT {
        return;
    }
    let groups = unsafe { std::slice::from_raw_parts(groups.cast::<GuestGroup>(), count as usize) };
    for group in groups {
        if group.kind != KIND_TEXTURE || group.records.is_null() || group.count == 0 || group.count > ENTRY_LIMIT {
            continue;
        }
        let records = unsafe { std::slice::from_raw_parts(group.records.cast::<GuestTextureBarrier>(), group.count as usize) };
        out.extend(
            records
                .iter()
                .filter(|r| r.layout[1] == LAYOUT_UNDEFINED && r.layout[0] != LAYOUT_UNDEFINED && r.resource != 0)
                .map(|r| r.resource),
        );
    }
}

pub(crate) fn decode_call(count: u32, groups: *const u8, read: &mut DecodedCall) {
    read.kept.clear();
    read.dropped = [0; 2];
    read.orders_indirect = false;
    read.widened = 0;
    read.any_access = 0;
    read.textures.clear();
    read.copies.clear();
    read.says.clear();
    read.clears.clear();
    read.candidates.clear();
    read.twins.clear();
    read.discards = false;
    read.refused = 0;
    #[cfg(feature = "diagnostics")]
    {
        read.told.clear();
        read.ranged_named.clear();
    }
    if groups.is_null() || count > GROUP_LIMIT {
        #[cfg(feature = "diagnostics")]
        stats::add(stats::GROUPS_REFUSED, 1);
        read.append_kept(ORDER_ALL);
    } else {
        let groups = unsafe { std::slice::from_raw_parts(groups.cast::<GuestGroup>(), count as usize) };
        #[cfg(feature = "diagnostics")]
        let mut pairs = stats::SEEN_PAIRS.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(feature = "diagnostics")]
        let pairs = pairs.get_or_insert_with(Default::default);
        #[cfg(feature = "diagnostics")]
        let mut objects = stats::ENTRY_RESOURCES.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(feature = "diagnostics")]
        let objects = objects.get_or_insert_with(Default::default);
        for group in groups {
            if group.records.is_null() || group.count == 0 || group.count > ENTRY_LIMIT {
                #[cfg(feature = "diagnostics")]
                stats::add(stats::GROUPS_REFUSED, 1);
                read.append_kept(ORDER_ALL);
                continue;
            }
            match group.kind {
                KIND_BUFFER => {
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<GuestBufferBarrier>(), group.count as usize)
                    };
                    #[cfg(feature = "diagnostics")]
                    stats::add(stats::GUEST_BUFFER_ENTRIES, u64::from(group.count));
                    for r in records {
                        let g = GlobalBarrier { sync: r.sync, access: r.access };
                        #[cfg(feature = "diagnostics")]
                        {
                            *pairs.entry(g).or_insert(0) += 1;
                            *objects.entry(r.resource).or_insert(0) += 1;
                        }
                        read.take(g);
                    }
                }
                KIND_TEXTURE => {
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<GuestTextureBarrier>(), group.count as usize)
                    };
                    #[cfg(feature = "diagnostics")]
                    stats::add(stats::GUEST_TEXTURE_ENTRIES, u64::from(group.count));
                    for r in records {
                        #[cfg(feature = "diagnostics")]
                        {
                            *pairs.entry(GlobalBarrier { sync: r.sync, access: r.access }).or_insert(0) += 1;
                            if r.sub[1] != 0 || r.sub[0] != ALL_SUBRESOURCES {
                                read.ranged_named.push(r.resource);
                            } else if let Some(t) = read.told.iter_mut().find(|t| t.0 == r.resource) {
                                t.1 = r.layout[1];
                            } else {
                                read.told.push((r.resource, r.layout[1]));
                            }
                        }
                        read.convert_texture_entry(r);
                    }
                }
                _ => {
                    #[cfg(feature = "diagnostics")]
                    stats::add(stats::GROUPS_REFUSED, 1);
                    read.append_kept(ORDER_ALL);
                }
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        stats::add(stats::GLOBALS_KEPT, read.kept.len() as u64);
        stats::add(stats::DROPPED_SYNC_BEFORE_NONE, u64::from(read.dropped[0]));
        stats::add(stats::DROPPED_SYNC_AFTER_NONE, u64::from(read.dropped[1]));
        stats::add(stats::GUEST_CALLS, 1);
        stats::add(stats::TEXTURE_BARRIERS_KEPT, read.textures.len() as u64);
        stats::add(stats::TEXTURE_ENTRIES_REFUSED, u64::from(read.refused));
        if read.kept.is_empty() && read.textures.is_empty() {
            stats::add(stats::CALLS_LEFT_EMPTY, 1);
        }
        if read.orders_indirect {
            stats::add(stats::CALLS_BEFORE_INDIRECT, 1);
        }
    }
}

impl DecodedCall {
    fn extend_for_clamp(&mut self) {
        for g in &mut self.kept {
            let before = *g;
            if g.sync[1] & SYNC_EXECUTE_INDIRECT != 0 {
                g.sync[1] |= SYNC_COMPUTE_SHADING;
            }
            if g.access[1] & ACCESS_INDIRECT_ARGUMENT != 0 {
                g.access[1] |= ACCESS_SHADER_RESOURCE;
            }
            self.widened += u32::from(*g != before);
        }
    }

    fn relax_access(&mut self) {
        for g in &mut self.kept {
            if !g.legal_as_global() {
                g.access = [ACCESS_COMMON, ACCESS_COMMON];
                self.any_access += 1;
            }
        }
        #[cfg(feature = "diagnostics")]
        stats::add(stats::GLOBALS_RELAXED, u64::from(self.any_access));
    }

    fn convert_texture_entry(&mut self, r: &GuestTextureBarrier) {
        use windows::core::Interface;
        let resource = r.resource as crate::device::object::This;
        let touch = crate::memory::alias_pool::rules::Touch::of_barrier(r.layout, r.flags);
        let Some((copy, twin)) = (!resource.is_null())
            .then(|| crate::memory::alias_pool::rules::touching(touch, || crate::textures::resource::host_side(resource)))
            .flatten()
        else {
            self.refused += 1;
            return;
        };
        if copy.rest().is_some() {
            return;
        }
        let depth_unordered = crate::textures::resource::depth_and_unordered(resource);
        let [mut before, mut after] = [0, 1].map(|i| translate_side(r.layout[i], r.access[i], r.sync[i], depth_unordered));
        let at = match self.copies.iter().position(|c| std::sync::Arc::ptr_eq(c, &copy)) {
            Some(at) => at,
            None => {
                self.copies.push(copy.clone());
                self.copies.len() - 1
            }
        };
        let twin_held = twin.is_some();
        if let Some(twin) = twin {
            let actions = twin_scope::decide(r.layout, r.flags);
            if actions.global {
                self.take(GlobalBarrier {
                    sync: r.sync,
                    access: r.access,
                });
            }
            match actions.copy {
                Some(true) => {
                    self.twins.push((true, at, twin, r.sub));
                    after = twin_read_after(after);
                }
                Some(false) => {
                    self.twins.push((false, at, twin, r.sub));
                    before = twin_written_before(before);
                }
                None => {}
            }
        }
        self.textures.push(TextureBarrier {
            sync: [before.2, after.2],
            access: [before.1, after.1],
            layout: [before.0, after.0],
            resource: copy.texture.as_raw(),
            sub: r.sub,
            flags: r.flags,
        });
        self.discards |= twin_scope::discards(r.layout, r.flags);
        let clear = discard::target(&copy, r.layout, r.flags);
        self.says.push((at, clear.is_some() || is_write_layout(r.layout[1])));
        if let Some(target) = clear {
            self.clears.push((self.textures.len() - 1, target));
        }
        let kept = crate::submission::keep_contents::on()
            && crate::submission::keep_contents::keeps_copy(&copy, r.layout, r.flags, || crate::textures::resource::pool_key(resource), || {
                format!(
                    "title texture {resource:p}, {}, its barrier out of UNDEFINED into layout {}",
                    crate::memory::alias_pool::rules::describe(&copy),
                    r.layout[1]
                )
            });
        self.candidates.push(crate::submission::keep_contents::candidate([before.0, after.0], twin_held, copy.shared(), kept));
    }

    fn append_kept(&mut self, g: GlobalBarrier) {
        self.orders_indirect |= g.orders_indirect();
        self.kept.push(g);
    }

    fn take(&mut self, mut g: GlobalBarrier) {
        if g.guest_can_emit() && crate::raytracing::absent::strips_barriers() {
            (g.sync, g.access) = crate::raytracing::absent::without_ray_tracing(g.sync, g.access);
        }
        if !g.guest_can_emit() {
            #[cfg(feature = "diagnostics")]
            stats::add(stats::VALUES_OUTSIDE_MAPPINGS, 1);
            self.append_kept(ORDER_ALL);
        } else if g.sync[0] == SYNC_NONE {
            self.dropped[0] += 1;
        } else if g.sync[1] == SYNC_NONE {
            self.dropped[1] += 1;
        } else {
            self.append_kept(g);
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn format_call(count: u32, groups: *const u8, read: &DecodedCall, recorded: &str) -> String {
    let mut text = String::from("title barriers:");
    if groups.is_null() || count > GROUP_LIMIT {
        text.push_str(&format!(" {count} groups at {groups:?}: not read"));
    } else {
        let groups = unsafe { std::slice::from_raw_parts(groups.cast::<GuestGroup>(), count as usize) };
        let mut first = true;
        for group in groups {
            let mut entry = |s: String| {
                text.push_str(if first { " " } else { "; " });
                text.push_str(&s);
                first = false;
            };
            match group.kind {
                _ if group.records.is_null() || group.count == 0 || group.count > ENTRY_LIMIT => {
                    entry(format!("group of type {} with {} records: not read", group.kind, group.count))
                }
                KIND_BUFFER => {
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<GuestBufferBarrier>(), group.count as usize)
                    };
                    for r in records {
                        let range = if (r.offset, r.size) == (0, u64::MAX) {
                            String::new()
                        } else {
                            format!(" range {:#x}+{:#x}", r.offset, r.size)
                        };
                        entry(format!(
                            "buffer {:#x}{range} {}",
                            r.resource,
                            GlobalBarrier { sync: r.sync, access: r.access }.text()
                        ));
                    }
                }
                KIND_TEXTURE => {
                    let records = unsafe {
                        std::slice::from_raw_parts(group.records.cast::<GuestTextureBarrier>(), group.count as usize)
                    };
                    for r in records {
                        let s = r.sub;
                        entry(format!(
                            "texture {:#x} sub {}+{} {}+{} plane {}+{} {} layout {}>{} flags {:#x}",
                            r.resource,
                            s[0],
                            s[1],
                            s[2],
                            s[3],
                            s[4],
                            s[5],
                            GlobalBarrier { sync: r.sync, access: r.access }.text(),
                            layout_label(r.layout[0]),
                            layout_label(r.layout[1]),
                            r.flags
                        ));
                    }
                }
                kind => entry(format!("group of unknown type {kind} with {} records", group.count)),
            }
        }
    }
    let widened = if read.widened > 0 {
        format!(" ({} given COMPUTE_SHADING / SHADER_RESOURCE for the clamp's read)", read.widened)
    } else {
        String::new()
    };
    let widened = if read.any_access > 0 {
        format!("{widened} ({} given any access: pairs no global barrier takes)", read.any_access)
    } else {
        widened
    };
    text.push_str(&format!(
        " -> {} global{widened}, {} dropped (SyncBefore NONE {}, SyncAfter NONE {}){}; {recorded}",
        read.kept.len(),
        read.dropped[0] + read.dropped[1],
        read.dropped[0],
        read.dropped[1],
        if read.orders_indirect { ", orders execute-indirect" } else { "" },
    ));
    text
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    ClampAfter,
    CopyBefore,
    CopyBetween,
    CopyAfter,
    #[cfg(feature = "diagnostics")]
    Dump,
}

impl Wait {
    fn as_barrier(self) -> GlobalBarrier {
        match self {
            Wait::ClampAfter => GlobalBarrier {
                sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
                access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
            },
            Wait::CopyBefore => GlobalBarrier { sync: [SYNC_ALL_SHADING, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] },
            Wait::CopyBetween => GlobalBarrier { sync: [SYNC_COPY, SYNC_COPY], access: [ACCESS_COPY_SOURCE, ACCESS_COPY_DEST] },
            Wait::CopyAfter => GlobalBarrier { sync: [SYNC_COPY, SYNC_ALL], access: [ACCESS_COPY_DEST, ACCESS_COMMON] },
            #[cfg(feature = "diagnostics")]
            Wait::Dump => GlobalBarrier { sync: [SYNC_ALL, SYNC_COPY], access: [ACCESS_COMMON, ACCESS_COMMON] },
        }
    }

    #[cfg(feature = "diagnostics")]
    fn label(self) -> &'static str {
        match self {
            Wait::ClampAfter => "after a clamp",
            Wait::CopyBefore => "before a copy on the card",
            Wait::CopyBetween => "between the copies through a list buffer",
            Wait::CopyAfter => "after a copy on the card",
            Wait::Dump => "before the dump's copies of the draw above",
        }
    }

    #[cfg(feature = "diagnostics")]
    fn counter_slot(self) -> usize {
        match self {
            Wait::ClampAfter => stats::SITE_CLAMP_AFTER,
            Wait::CopyBefore => stats::SITE_COPY_BEFORE,
            Wait::CopyBetween => stats::SITE_COPY_BETWEEN,
            Wait::CopyAfter => stats::SITE_COPY_AFTER,
            Wait::Dump => stats::SITE_DUMP,
        }
    }
}

pub(crate) fn wait(list: &HostList, wait: Wait) {
    #[cfg(feature = "diagnostics")]
    {
        let line = || format!("wait (ours, {}): global {}", wait.label(), wait.as_barrier().text());
        if wait == Wait::Dump {
            crate::diag::capture::preserve_op_line(|| list.note_op(line));
        } else {
            list.note_op(line);
        }
        count_call_at(list, wait.counter_slot());
    }
    #[cfg(feature = "diagnostics")]
    crate::passes::by(wait.counter_slot());
    list.list7.global_barrier(wait.as_barrier());
}

pub(crate) fn record_global(list: &ID3D12GraphicsCommandList7, barrier: GlobalBarrier) {
    issue_barriers(list, &[barrier], &[]);
}

pub(crate) fn record_groups(list: &ID3D12GraphicsCommandList7, globals: &[GlobalBarrier], textures: &[TextureBarrier]) {
    if !(globals.is_empty() && textures.is_empty()) {
        issue_barriers(list, globals, textures);
    }
}

fn issue_barriers(list7: &ID3D12GraphicsCommandList7, globals: &[GlobalBarrier], textures: &[TextureBarrier]) {
    let mut groups = [D3D12_BARRIER_GROUP::default(), D3D12_BARRIER_GROUP::default()];
    let mut count = 0;
    if !globals.is_empty() {
        groups[count] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: globals.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: globals.as_ptr().cast() },
        };
        count += 1;
    }
    if !textures.is_empty() {
        groups[count] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_TEXTURE,
            NumBarriers: textures.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: textures.as_ptr().cast() },
        };
        count += 1;
    }
    unsafe { list7.Barrier(&groups[..count]) };
}

pub(crate) fn title_groups(list: &HostList, count: u32, groups: *const u8) -> bool {
    thread_local! {
        static DECODED: std::cell::RefCell<DecodedCall> = Default::default();
    }
    DECODED.with_borrow_mut(|read| {
        self::decode_call(count, groups, read);
        read.extend_for_clamp();
        read.relax_access();
        if crate::submission::keep_contents::on() {
            crate::submission::keep_contents::entries(list, &mut read.textures, &read.says, &read.copies, &read.candidates);
        }
        #[cfg(feature = "diagnostics")]
        list.note_op(|| {
            let recorded = if read.kept.is_empty() && read.textures.is_empty() {
                "nothing recorded".to_owned()
            } else {
                format!(
                    "{} global and {} texture barriers ({} shared targets cleared, {} twins given their depth textures, {} depth textures their twins)",
                    read.kept.len(),
                    read.textures.len(),
                    read.clears.len(),
                    read.twins.iter().filter(|t| t.0).count(),
                    read.twins.iter().filter(|t| !t.0).count(),
                )
            };
            format_call(count, groups, read, &recorded)
        });
        #[cfg(feature = "diagnostics")]
        note_declared(list, read);
        for (texture, &(at, says)) in read.textures.iter().zip(&read.says) {
            list.stated(&read.copies[at], texture.sub, texture.layout[1], says);
        }
        let forget = read.discards && twin_scope::on();
        if forget {
            list.list.contents_may_change();
        }
        for (_, at, twin, sub) in read.twins.iter().filter(|t| !t.0) {
            list.twin_out(&read.copies[*at], twin, *sub);
        }
        if !(read.kept.is_empty() && read.textures.is_empty()) {
            #[cfg(feature = "diagnostics")]
            crate::passes::by(stats::SITE_TITLE);
            discard::record(list, read);
            #[cfg(feature = "diagnostics")]
            count_call_at(list, stats::SITE_TITLE);
        }
        if forget {
            list.list.contents_may_change();
        }
        for (_, at, twin, sub) in read.twins.iter().filter(|t| t.0) {
            list.twin_in(&read.copies[*at], twin, *sub);
        }
        read.textures.clear();
        read.copies.clear();
        read.twins.clear();
        read.orders_indirect
    })
}

pub(crate) fn title_transition(list: &HostList, resource: usize, subresource: u32, before: u32, after: u32) {
    let record = GuestTextureBarrier {
        sync: [SYNC_ALL, SYNC_ALL],
        access: [ACCESS_COMMON, ACCESS_COMMON],
        layout: [state_layout(before), state_layout(after)],
        resource,
        sub: [subresource, 0, 0, 0, 0, 0],
        flags: 0,
        _pad: 0,
    };
    let group = GuestGroup { kind: KIND_TEXTURE, count: 1, records: std::ptr::from_ref(&record).cast() };
    title_groups(list, 1, std::ptr::from_ref(&group).cast());
}

pub(crate) fn sync_wait(list: &HostList) {
    #[cfg(feature = "diagnostics")]
    crate::passes::by(stats::SITE_SYNC);
    list.list7.global_barrier(ORDER_ALL);
    #[cfg(feature = "diagnostics")]
    count_call_at(list, stats::SITE_SYNC);
}

pub(crate) fn sync_on(list: &ID3D12GraphicsCommandList) -> windows::core::Result<()> {
    issue_barriers(&list.cast()?, &[ORDER_ALL], &[]);
    Ok(())
}

#[cfg(feature = "diagnostics")]
#[derive(Default)]
pub(crate) struct Marks {
    id: u64,
    targets: u64,
    since_draw: u32,
    calls: u64,
    ordering: u64,
    stated: std::collections::HashMap<usize, Option<u32>>,
    pending: Vec<(usize, u32, (&'static str, u32))>,
}

#[cfg(feature = "diagnostics")]
fn list_marks(list: &HostList) -> std::sync::MutexGuard<'_, Marks> {
    let mut marks = list.barrier_marks();
    let id = list.id();
    if marks.id != id {
        *marks = Marks { id, ..Default::default() };
    }
    marks
}

#[cfg(feature = "diagnostics")]
fn note_declared(list: &HostList, read: &DecodedCall) {
    if read.told.is_empty() && read.ranged_named.is_empty() {
        return;
    }
    let mut marks = list_marks(list);
    for &(resource, after) in &read.told {
        marks.stated.insert(resource, Some(after));
    }
    for &resource in &read.ranged_named {
        marks.stated.insert(resource, None);
    }
}

#[cfg(feature = "diagnostics")]
fn usable_states(layout: u32) -> u32 {
    const SHADER_READ_STATES: u32 = 0x40 | 0x80;
    match layout {
        0 => SHADER_READ_STATES | 0x400 | 0x800,
        1 => SHADER_READ_STATES | 0x800,
        2 => 0x4,
        3 => 0x8,
        4 => 0x10 | 0x20,
        5 => 0x20,
        6 => SHADER_READ_STATES | 0x800,
        7 => 0x800,
        8 => 0x400,
        9 => 0x2000,
        10 => 0x1000,
        31 => SHADER_READ_STATES | 0x400 | 0x800,
        18 => SHADER_READ_STATES | 0x400 | 0x800 | 0x8,
        19 => SHADER_READ_STATES | 0x800 | 0x20 | 0x2000,
        20 => 0x8,
        21 => SHADER_READ_STATES,
        22 => 0x800,
        23 => 0x400,
        _ => 0,
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn used(list: &HostList, resource: usize, wanted: u32, at: &'static std::panic::Location<'static>) {
    use stats::UseClass;
    let site = (at.file(), at.line());
    let said = {
        let mut marks = list_marks(list);
        let Some(&said) = marks.stated.get(&resource) else {
            marks.pending.push((resource, wanted, site));
            return;
        };
        said
    };
    classify_use(said, wanted, site, [UseClass::Stated, UseClass::Other, UseClass::Ranged]);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn submitted(list: &HostList) {
    use stats::UseClass;
    let (pending, stated) = {
        let mut marks = list_marks(list);
        let stated: Vec<(usize, Option<u32>)> = marks.stated.iter().map(|(&r, &s)| (r, s)).collect();
        (std::mem::take(&mut marks.pending), stated)
    };
    if pending.is_empty() && stated.is_empty() {
        return;
    }
    let said: Vec<Option<Option<u32>>> = {
        let mut named = stats::DECLARED_LAYOUTS.lock().unwrap_or_else(|e| e.into_inner());
        let named = named.get_or_insert_with(Default::default);
        let said = pending.iter().map(|p| named.get(&p.0).copied()).collect();
        named.extend(stated);
        said
    };
    for (&(_, wanted, site), said) in pending.iter().zip(said) {
        match said {
            Some(said) => classify_use(said, wanted, site, [UseClass::EarlierStated, UseClass::EarlierOther, UseClass::EarlierRanged]),
            None => classify_use(None, wanted, site, [UseClass::Never; 3]),
        }
    }
}

#[cfg(feature = "diagnostics")]
fn classify_use(said: Option<u32>, wanted: u32, site: (&'static str, u32), classes: [stats::UseClass; 3]) {
    let holds = |layout: u32| {
        if wanted == 0 { matches!(layout, 0 | 18) } else { usable_states(layout) & wanted == wanted }
    };
    let class = match said {
        Some(layout) if holds(layout) => classes[0],
        Some(layout) => {
            let mut other = stats::MISFITS_BY_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
            *other.get_or_insert_with(Default::default).entry((layout, wanted)).or_insert(0) += 1;
            classes[1]
        }
        None => classes[2],
    };
    let mut moved = stats::USES_BY_SITE.lock().unwrap_or_else(|e| e.into_inner());
    moved.get_or_insert_with(Default::default).entry(site).or_insert([0; 7])[class as usize] += 1;
}

#[cfg(feature = "diagnostics")]
pub(crate) fn count_call_at(list: &HostList, site: usize) {
    stats::add(site, 1);
    let mut marks = list_marks(list);
    marks.since_draw += 1;
    marks.calls += 1;
}

#[cfg(feature = "diagnostics")]
pub(crate) fn other_barrier(list: &HostList) {
    list_marks(list).calls += 1;
}

#[cfg(feature = "diagnostics")]
pub(crate) fn title_ordered_indirect(list: &HostList) {
    list_marks(list).ordering += 1;
}

#[cfg(feature = "diagnostics")]
pub(crate) fn epochs(list: &HostList) -> (u64, u64) {
    let marks = list_marks(list);
    (marks.calls, marks.ordering)
}

#[cfg(feature = "diagnostics")]
pub(crate) fn drawn(list: &HostList, targets: u64) {
    let mut marks = list_marks(list);
    if marks.targets == targets {
        stats::add(stats::CALLS_BETWEEN_DRAWS, u64::from(marks.since_draw));
    }
    marks.targets = targets;
    marks.since_draw = 0;
}

#[cfg(feature = "diagnostics")]
pub(crate) enum Execution {
    Bound(bool),
    Elsewhere,
    Clamped,
}

#[cfg(feature = "diagnostics")]
pub(crate) fn execution(e: Execution, first: bool) {
    stats::add(
        match e {
            Execution::Bound(true) => stats::EXECUTIONS_BOUND_ORDERED,
            Execution::Bound(false) => stats::EXECUTIONS_BOUND_UNORDERED,
            Execution::Elsewhere => stats::EXECUTIONS_UNBOUND,
            Execution::Clamped => stats::EXECUTIONS_CLAMPED,
        },
        1,
    );
    if first {
        stats::add(stats::EXECUTIONS_FIRST_IN_LIST, 1);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn unordered(indirect: bool) {
    stats::add(if indirect { stats::UAV_REBINDS_INDIRECT } else { stats::UAV_REBINDS_OTHER }, 1);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn sync_seen(list: &HostList, cache: bool, flags: u32, control: u32, recorded: &str) {
    stats::add(if cache { stats::PIPELINE_SYNC_418 } else { stats::PIPELINE_SYNC_420 }, 1);
    list.note_op(|| {
        format!(
            "pipeline sync {} flags {flags:#x} control {control:#x}: {recorded}",
            if cache { "0x418 (caches)" } else { "0x420 (wait for earlier work)" }
        )
    });
}

#[cfg(feature = "diagnostics")]
pub(crate) mod stats {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use super::GlobalBarrier;

    pub(crate) const GUEST_CALLS: usize = 0;
    pub(crate) const GUEST_BUFFER_ENTRIES: usize = 1;
    pub(crate) const GUEST_TEXTURE_ENTRIES: usize = 2;
    pub(crate) const GLOBALS_KEPT: usize = 3;
    pub(crate) const DROPPED_SYNC_BEFORE_NONE: usize = 4;
    pub(crate) const DROPPED_SYNC_AFTER_NONE: usize = 5;
    pub(crate) const CALLS_LEFT_EMPTY: usize = 6;
    pub(crate) const GROUPS_REFUSED: usize = 7;
    pub(crate) const VALUES_OUTSIDE_MAPPINGS: usize = 8;
    pub(crate) const CALLS_BEFORE_INDIRECT: usize = 9;
    pub(crate) const EXECUTIONS_FIRST_IN_LIST: usize = 10;
    pub(crate) const EXECUTIONS_BOUND_ORDERED: usize = 11;
    pub(crate) const EXECUTIONS_BOUND_UNORDERED: usize = 12;
    pub(crate) const EXECUTIONS_UNBOUND: usize = 13;
    pub(crate) const EXECUTIONS_CLAMPED: usize = 14;
    pub(crate) const SITE_TITLE: usize = 15;
    pub(crate) const SITE_COPY_BEFORE: usize = 16;
    pub(crate) const SITE_COPY_BETWEEN: usize = 17;
    pub(crate) const SITE_COPY_AFTER: usize = 18;
    pub(crate) const SITE_DUMP: usize = 19;
    pub(crate) const SITE_SYNC: usize = 20;
    pub(crate) const CALLS_BETWEEN_DRAWS: usize = 21;
    pub(crate) const PIPELINE_SYNC_418: usize = 22;
    pub(crate) const PIPELINE_SYNC_420: usize = 23;
    pub(crate) const SITE_CLAMP_AFTER: usize = 24;
    pub(crate) const UAV_REBINDS_INDIRECT: usize = 25;
    pub(crate) const UAV_REBINDS_OTHER: usize = 26;
    pub(crate) const GLOBALS_RELAXED: usize = 27;
    pub(crate) const TEXTURE_BARRIERS_KEPT: usize = 28;
    pub(crate) const TEXTURE_ENTRIES_REFUSED: usize = 29;
    pub(crate) const BRACKETED_RANGES: usize = 30;
    pub(crate) const TWINS_IN: usize = 31;
    pub(crate) const TWINS_OUT: usize = 32;
    pub(crate) const TWINS_NOT: usize = 33;
    const COUNTER_LEN: usize = 34;

    static TOTALS: [AtomicU64; COUNTER_LEN] = [const { AtomicU64::new(0) }; COUNTER_LEN];
    pub(crate) static SEEN_PAIRS: Mutex<Option<HashMap<GlobalBarrier, u64>>> = Mutex::new(None);
    pub(crate) static ENTRY_RESOURCES: Mutex<Option<HashMap<usize, u64>>> = Mutex::new(None);

    pub(crate) fn add(c: usize, n: u64) {
        TOTALS[c].fetch_add(n, Relaxed);
    }

    #[derive(Clone, Copy)]
    pub(crate) enum UseClass {
        Stated = 0,
        Other = 1,
        Ranged = 2,
        EarlierStated = 3,
        EarlierOther = 4,
        EarlierRanged = 5,
        Never = 6,
    }
    pub(crate) static USES_BY_SITE: Mutex<Option<HashMap<(&'static str, u32), [u64; 7]>>> = Mutex::new(None);
    pub(crate) static MISFITS_BY_LAYOUT: Mutex<Option<HashMap<(u32, u32), u64>>> = Mutex::new(None);
    pub(crate) static DECLARED_LAYOUTS: Mutex<Option<HashMap<usize, Option<u32>>>> = Mutex::new(None);

    pub(crate) fn report(frames: f64) {
        let c: Vec<f64> = TOTALS.iter().map(|a| a.swap(0, Relaxed) as f64 / frames).collect();
        let pairs = SEEN_PAIRS.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let objects = ENTRY_RESOURCES.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let mut objects: Vec<(usize, u64)> = objects.into_iter().collect();
        objects.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let most = objects.first().map_or_else(
            || "none".to_owned(),
            |&(object, n)| {
                let size = crate::textures::resource::buffer_bytes(object as crate::device::object::This)
                    .map_or_else(|| "not a title buffer now".to_owned(), |(_, size)| format!("{size:#x} bytes"));
                format!("{:.1} name the most-named object {object:#x} ({size})", n as f64 / frames)
            },
        );
        let others: u64 = objects.iter().skip(1).map(|&(_, n)| n).sum();
        tracing::debug!(
            "  title barriers per frame: {:.1} calls ({:.1} with nothing passed to the host, {:.1} with an entry \
             ordering execute-indirect after it); entries {:.1} buffer, {:.1} texture; of the buffer entries {:.1} \
             kept as global barriers ({:.1} of them given any access, their pair being none a global barrier takes), \
             dropped {:.1} with SyncBefore NONE and {:.1} with SyncAfter NONE; of the texture entries {:.1} passed as \
             texture barriers on their host textures and {:.1} not (the host refused the texture; must be 0); {:.1} \
             groups of an unknown type or count and {:.1} entries with a value outside the title's mappings, each \
             made a full barrier; of the buffer entries {most}, {:.1} name {} other objects",
            c[GUEST_CALLS],
            c[CALLS_LEFT_EMPTY],
            c[CALLS_BEFORE_INDIRECT],
            c[GUEST_BUFFER_ENTRIES],
            c[GUEST_TEXTURE_ENTRIES],
            c[GLOBALS_KEPT],
            c[GLOBALS_RELAXED],
            c[DROPPED_SYNC_BEFORE_NONE],
            c[DROPPED_SYNC_AFTER_NONE],
            c[TEXTURE_BARRIERS_KEPT],
            c[TEXTURE_ENTRIES_REFUSED],
            c[GROUPS_REFUSED],
            c[VALUES_OUTSIDE_MAPPINGS],
            others as f64 / frames,
            objects.len().saturating_sub(1),
        );
        tracing::debug!(
            "  the layer's own on title textures per frame: {:.1} subresource ranges taken to a copy layout and back at \
             a submission (uploads, the copy back, the capture, the present); at the title's barriers of depth \
             textures with a colour twin, {:.1} twins given what the depth texture holds (entering UNORDERED_ACCESS) \
             and {:.1} depth textures what the twin holds (leaving it), {:.1} not given (a range of a depth texture \
             with a stencil plane; must be 0)",
            c[BRACKETED_RANGES],
            c[TWINS_IN],
            c[TWINS_OUT],
            c[TWINS_NOT],
        );
        {
            let moved = USES_BY_SITE.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
            let other = MISFITS_BY_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
            let mut sites: Vec<((&'static str, u32), [u64; 7])> = moved.into_iter().collect();
            sites.sort_by_key(|(_, n)| std::cmp::Reverse(n.iter().sum::<u64>()));
            let mut all = [0u64; 7];
            for (_, n) in &sites {
                for (a, n) in all.iter_mut().zip(n) {
                    *a += n;
                }
            }
            let per = |n: u64| n as f64 / frames;
            let row = |n: &[u64; 7]| {
                let n: Vec<String> = n.iter().map(|&n| format!("{:.1}", per(n))).collect();
                n.join(" / ")
            };
            let by_site: Vec<String> = sites
                .iter()
                .take(16)
                .map(|((file, line), n)| format!("{}:{line} {}", file.rsplit(['/', '\\']).next().unwrap_or(file), row(n)))
                .collect();
            let mut other: Vec<((u32, u32), u64)> = other.into_iter().collect();
            other.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
            let other: Vec<String> = other
                .iter()
                .take(8)
                .map(|((layout, wanted), n)| {
                    format!("layout {} for state {wanted:#x} {:.1}", super::layout_label(*layout), per(*n))
                })
                .collect();
            tracing::debug!(
                "  uses of title textures by the title's commands per frame (once a list and texture and kind of use), by \
                 what the title's barriers said of the texture (its last one in the same list left the whole texture \
                 in a layout that holds the use / in one that does not / named a range of it / none in the list yet, \
                 and the last one of the lists submitted before it left it in a layout that holds the use / in one \
                 that does not / named a range of it / no title barrier submitted before named it: a texture the \
                 title does not track, in the common layout): {} in all; by the use's place in the code: {}; those \
                 in a layout that does not hold the use (must be none): {}",
                row(&all),
                by_site.join("; "),
                if other.is_empty() { "none".to_owned() } else { other.join(", ") },
            );
        }
        let mut pairs: Vec<(GlobalBarrier, u64)> = pairs.into_iter().collect();
        pairs.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let all = pairs.len();
        let top: Vec<String> =
            pairs.iter().take(10).map(|(g, n)| format!("{} {:.1}", g.text(), *n as f64 / frames)).collect();
        tracing::debug!(
            "  title barrier entries per frame by their values, the ten most frequent of {all}: {}",
            top.join(", ")
        );
        tracing::debug!(
            "  indirect executions of the title's own record per frame, by what orders the record: {:.1} unclamped \
             with the record in a UAV range bound earlier in its host list, {:.1} of them with a title barrier \
             ordering execute-indirect after the last such bind and {:.1} with none; {:.1} unclamped with the record \
             bound as a UAV nowhere earlier in its host list (written in another list or not by a shader: the dump's \
             scan places them); {:.1} clamped; {:.1} the first of their host list",
            c[EXECUTIONS_BOUND_ORDERED] + c[EXECUTIONS_BOUND_UNORDERED],
            c[EXECUTIONS_BOUND_ORDERED],
            c[EXECUTIONS_BOUND_UNORDERED],
            c[EXECUTIONS_UNBOUND],
            c[EXECUTIONS_CLAMPED],
            c[EXECUTIONS_FIRST_IN_LIST],
        );
        tracing::debug!(
            "  commands per frame binding an unordered access view that a command which may store bound earlier in \
             the same host list, with no barrier call between: {:.1} indirect executions, {:.1} draws and dispatches \
             (views: textures by resource, buffers by title range, root views by address and set size, a table \
             entry's first view; views a program picks from the heap by index are not seen)",
            c[UAV_REBINDS_INDIRECT],
            c[UAV_REBINDS_OTHER],
        );
        tracing::debug!(
            "  host barrier calls per frame by site: {:.1} for the title's groups, {:.1} before, {:.1} between and \
             {:.1} after copies on the card, {:.1} before the dump's copies, {:.1} for pipeline syncs, {:.1} after a \
             clamp; {:.1} of these between \
             two draws of one target set in a host list (an upper bound on the render passes they end); pipeline \
             syncs seen: {:.1} 0x420, {:.1} 0x418",
            c[SITE_TITLE],
            c[SITE_COPY_BEFORE],
            c[SITE_COPY_BETWEEN],
            c[SITE_COPY_AFTER],
            c[SITE_DUMP],
            c[SITE_SYNC],
            c[SITE_CLAMP_AFTER],
            c[CALLS_BETWEEN_DRAWS],
            c[PIPELINE_SYNC_420],
            c[PIPELINE_SYNC_418],
        );
    }
}
