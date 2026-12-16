// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::{D3D12_VIEWPORT, ID3D12Resource};

macro_rules! once {
    ($($arg:tt)*) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| tracing::warn!($($arg)*));
    }};
}

mod bind;
pub(crate) mod census;
mod constants;
#[cfg(feature = "diagnostics")]
mod diffuse_views;
mod entries;
mod fixed_states;
mod heap;
mod indirect;
mod interior;
mod listing;
mod memo;
mod mesh_inputs;
#[cfg(feature = "diagnostics")]
mod probes;
mod quad;
mod rayless_light;
mod readable;
mod record;
pub(super) mod record_census;
mod record_stand;
pub(super) use record_stand::enabled as stand_enabled;
mod roots;
mod stale_slots;
mod state;
mod tables;
#[cfg(feature = "diagnostics")]
mod unordered;

#[cfg(feature = "diagnostics")]
pub(crate) use self::diffuse_views::{Via, ViewFacts};
pub(crate) use self::heap::{
    GateAt, HEAP_BUFFER_MICROS, HEAP_BUFFER_PASSES, HEAP_PASS_VIEWS, HEAP_PASS_WHY, HeapPassWait,
    heap_gate_line, heap_gone, heap_refresh_ahead, heap_watch_index, picks_census,
};
pub(crate) use self::tables::list_room;
#[cfg(feature = "diagnostics")]
pub(crate) use self::heap::{HEAP_SWEEP_FOUND, HEAP_VIEWS_ELSEWHERE};
#[cfg(feature = "diagnostics")]
pub(crate) use self::listing::take_frame;
#[cfg(feature = "diagnostics")]
pub(crate) use self::quad::{quad_variant_made, quad_variant_translated};
#[cfg(feature = "diagnostics")]
pub(crate) use self::record::input_report;
pub(crate) use self::state::{blend_factor, depth_bounds, scissors, stencil_ref, viewports};

use self::entries::Seen;
use self::memo::Memo;
use self::quad::Quad;
use self::roots::Sent;
use self::tables::{Built, Persistent, Placed, SlotTable};
#[cfg(feature = "diagnostics")]
use self::unordered::Views;
#[cfg(feature = "diagnostics")]
use self::{indirect::split_report, quad::quad_report};

#[derive(Debug, Clone, Default)]
enum Root {
    #[default]
    None,
    Table(u64),
    Constants(Vec<u32>),
    View(u64, u64),
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct VertexView {
    address: u64,
    size: u32,
    stride: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct IndexView {
    address: u64,
    size: u32,
    format: u32,
}

const DEPTH_WRITE: u32 = 0x10;
const DEPTH_READ: u32 = 0x20;

thread_local! {
    static STORES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    #[cfg(feature = "diagnostics")]
    static CELLS_READ: std::cell::Cell<(usize, usize, u64)> = const { std::cell::Cell::new((0, 0, 0)) };
    static CAST_USE: std::cell::RefCell<CastUse> = const {
        std::cell::RefCell::new(CastUse {
            written: Vec::new(),
            #[cfg(feature = "diagnostics")]
            read: Vec::new(),
            #[cfg(feature = "diagnostics")]
            both: false,
        })
    };
}

pub(crate) const BAKE_PIXEL_SHADERS: [&str; 4] =
    ["c0a7fe77b1862e10", "0d1575a396dfe513", "b7cfd8dda91ebb6b", "280967ad158cee0b"];

#[cfg(feature = "diagnostics")]
pub(crate) fn window_report(frames: f64) {
    split_report(frames);
    quad_report(frames);
    let views = UPLOAD_VIEWS[0].swap(0, Ordering::Relaxed);
    let bytes = UPLOAD_VIEWS[1].swap(0, Ordering::Relaxed);
    if views > 0 {
        tracing::debug!(
            "  root views inside a block their list handed out (the list's allocation method): {:.1} a frame, {:.3} MB \
             a frame of blocks shown from the list's upload memory, no copy of title memory",
            views as f64 / frames,
            bytes as f64 / 1e6 / frames,
        );
    }
}

#[derive(Default)]
pub(crate) struct State {
    pipeline: usize,
    effects: u8,
    heaps: [usize; 2],
    graphics: Vec<Root>,
    compute: Vec<Root>,
    vertex: [VertexView; 32],
    index: IndexView,
    targets: Vec<usize>,
    depth: usize,
    targets_key: u64,
    depth_state: u32,
    targets_noted: Option<((u64, u64), u32)>,
    rect_target: Option<crate::diag::arc_rect::Target>,
    topology: u32,
    topology_set: bool,
    target_handles: Vec<u64>,
    depth_handle: u64,
    targets_set: bool,
    target_views: Vec<crate::submission::descriptor::RtvRecord>,
    depth_view: Option<crate::submission::descriptor::RtvRecord>,
    viewports: Vec<D3D12_VIEWPORT>,
    scissors: Vec<RECT>,
    blend: Option<[f32; 4]>,
    stencil: Option<u32>,
    depth_bounds: Option<[f32; 2]>,
    quad_mask: Option<u64>,
    quad_classed: Option<(usize, Quad)>,
    quad_bits: u32,
    #[cfg(feature = "diagnostics")]
    quad_unused: bool,
    #[cfg(feature = "diagnostics")]
    views: Views,
    host_pipeline: usize,
    host_roots: [usize; 2],
    sent: Sent,
    host_heaps: [usize; 2],
    heap_tables: [(u64, u64); 3],
    dynamic: Vec<crate::submission::descriptor::DynamicRun>,
    held: Vec<HeldResource>,
    live: crate::submission::descriptor::stage::Live,
    seen: Seen,
    record_words: entries::by_record::RecordWords,
    kept_lists: tables::kept::KeptLists,
    root_uav_slots: crate::host::FastMap<(usize, u64, u64), RootSlot>,
    table_slots: [Vec<SlotTable>; 2],
    persistent: Vec<Persistent>,
    lent: Option<Box<Built>>,
    room_counted: u64,
    singles: (usize, Vec<u32>),
    list_views: crate::host::FastMap<(usize, usize), u32>,
    tables_gone: bool,
    upload_blocks: Vec<UploadBlock>,
    part: u64,
    scratch: Scratch,
    memo: Memo,
    input_vertex: Option<InputKey>,
    input_index: Option<InputKey>,
    input_copies: Vec<(bool, std::sync::Arc<crate::memory::shadow::Shadow>, u64, u64)>,
    posed: fixed_states::Posed,
}

type InputKey = ((u64, u64), u64, u64, u32);

struct HeldResource(#[allow(dead_code)] ID3D12Resource);
unsafe impl Send for HeldResource {}

#[derive(Default)]
struct Scratch {
    values: Vec<u32>,
    made: Vec<(u8, u32)>,
    addresses: Vec<u64>,
    constants: Vec<u32>,
    words: tables::StageWords,
    starts: Vec<Placed>,
    selected: Vec<u32>,
    fills: Vec<(usize, usize)>,
    direct: Vec<u64>,
    direct_rows: u32,
}

impl Scratch {
    fn clear(&mut self) {
        use crate::host::Reuse;
        let Scratch {
            values,
            made,
            addresses,
            constants,
            words,
            starts,
            selected,
            fills,
            direct,
            direct_rows,
        } = self;
        values.reuse();
        made.reuse();
        addresses.reuse();
        constants.reuse();
        words.clear();
        starts.reuse();
        selected.reuse();
        fills.reuse();
        direct.reuse();
        *direct_rows = 0;
    }
}

struct UploadBlock {
    start: u64,
    len: u64,
    copy: Option<(ID3D12Resource, u64, u64)>,
}

#[cfg(feature = "diagnostics")]
static UPLOAD_VIEWS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

static RAN: crate::submission::spread_counts::Spread<2> = crate::submission::spread_counts::Spread::new();
const RAN_DRAWS: usize = 0;
const RAN_DISPATCHES: usize = 1;

#[inline]
fn count_drawn() {
    RAN.add(RAN_DRAWS, 1);
}

#[inline]
fn count_dispatched() {
    RAN.add(RAN_DISPATCHES, 1);
}

pub(crate) fn drawn() -> u64 {
    RAN.get(RAN_DRAWS)
}

pub(crate) fn take_dropped() -> u64 {
    DROPPED.swap(0, Ordering::Relaxed)
}

pub(crate) fn dropped_now() -> u64 {
    DROPPED.load(Ordering::Relaxed)
}

static DROPPED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn dispatched() -> u64 {
    RAN.get(RAN_DISPATCHES)
}

type RootSlot = (u32, Option<std::sync::Arc<crate::memory::shadow::Shadow>>);

const TRIANGLE_FAN: u32 = 6;
const RECTANGLES: u32 = 17;
const LINE_LOOP: u32 = 18;
const QUADS: u32 = 19;
const QUAD_STRIP: u32 = 20;

struct CastUse {
    written: Vec<usize>,
    #[cfg(feature = "diagnostics")]
    read: Vec<usize>,
    #[cfg(feature = "diagnostics")]
    both: bool,
}

impl CastUse {
    fn clear(&mut self) {
        self.written.clear();
        #[cfg(feature = "diagnostics")]
        {
            self.read.clear();
            self.both = false;
        }
    }

    fn read(&mut self, texture: usize) -> bool {
        let written = self.written.contains(&texture);
        #[cfg(feature = "diagnostics")]
        {
            self.read.push(texture);
            self.both |= written;
        }
        written
    }

    fn wrote(&mut self, texture: usize) {
        self.written.push(texture);
        #[cfg(feature = "diagnostics")]
        if !self.read.is_empty() && self.read.contains(&texture) {
            self.both = true;
        }
    }
}
