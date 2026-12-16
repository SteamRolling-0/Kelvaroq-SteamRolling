// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::submission::descriptor::View;
use crate::host::HostList;
use crate::device::object::This;
use crate::pipeline::host::HostPipeline;

const FOOTPRINT_ALIGNMENT: u64 = 512;
const SAVE_READBACK_BYTES: u64 = 64 << 20;
const ABANDON_AFTER_FRAMES: u64 = 120;

struct PickedProgram {
    prefix: String,
    textures: bool,
}

const RING_KEPT_FRAMES: usize = 8;
const CONSTANT_BYTES_MAX: u32 = 4096;
const RING_SAVES_MAX: u32 = 6;
const RING_SAVE_SPACING: u64 = 120;
const FLASH_SAMPLE_ROWS: u32 = 36;
const FLASH_BLOCK_COLUMNS: u32 = 32;
const FLASH_LUMA_JUMP: f32 = 0.06;
const FLASH_NEIGHBOUR_TOLERANCE: f32 = 0.02;
const FLASH_MIN_BLOCKS: u32 = 1;
const CROP_MIN_SIDE: u32 = 64;

struct Config {
    watch: Vec<PickedProgram>,
    first: u32,
    copies: u32,
    consts: u32,
    ring: u64,
    flash: bool,
    crop: Option<[f32; 4]>,
    depth: bool,
    pool: u64,
    chunk: u64,
    backlog: u64,
    session_cap: u64,
}

fn var<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

fn load_settings() -> Option<&'static Config> {
    static RECORDER_SETTINGS: OnceLock<Option<Config>> = OnceLock::new();
    RECORDER_SETTINGS.get_or_init(parse_settings).as_ref()
}

fn parse_settings() -> Option<Config> {
    let list = std::env::var("KELVAROQ_RECORD").ok()?;
    let mut watch = Vec::new();
    for entry in list.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (hash, mode) = entry.split_once(':').unwrap_or((entry, ""));
        let hash = hash.trim().trim_start_matches("0x").to_ascii_lowercase();
        let mode = mode.trim();
        if !matches!(hash.len(), 8 | 16) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || !matches!(mode, "" | "c") {
            tracing::warn!("KELVAROQ_RECORD: {entry:?} is not 8 or 16 hex digits with an optional :c; left out");
            continue;
        }
        watch.push(PickedProgram { prefix: hash, textures: mode != "c" });
    }
    if watch.is_empty() {
        tracing::warn!("KELVAROQ_RECORD: names no program, the pass recorder is off");
        return None;
    }
    let crop = std::env::var("KELVAROQ_RECORD_CROP").ok().and_then(|v| {
        let f: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let ok = f.len() == 4
            && f.iter().all(|x| (0.0..=1.0).contains(x))
            && f[2] > 0.0
            && f[3] > 0.0
            && f[0] + f[2] <= 1.0 + 1e-6
            && f[1] + f[3] <= 1.0 + 1e-6;
        if !ok {
            tracing::warn!("KELVAROQ_RECORD_CROP: {v:?} is not x,y,w,h in fractions of a texture, textures are copied whole");
        }
        ok.then(|| [f[0], f[1], f[2], f[3]])
    });
    let mb = |name: &str, default: u64| var(name, default).max(1) << 20;
    let c = Config {
        watch,
        first: var("KELVAROQ_RECORD_FIRST", 4u32).max(1),
        copies: var("KELVAROQ_RECORD_COPIES", 64u32),
        consts: var("KELVAROQ_RECORD_CONSTANTS", 512u32),
        ring: mb("KELVAROQ_RECORD_RING_MB", 2048),
        flash: std::env::var_os("KELVAROQ_RECORD_FLASH").is_some_and(|v| v == "1"),
        crop,
        depth: var("KELVAROQ_RECORD_DEPTH", 1u32) != 0,
        pool: mb("KELVAROQ_RECORD_POOL_MB", 1024),
        chunk: mb("KELVAROQ_RECORD_CHUNK_MB", 128),
        backlog: mb("KELVAROQ_RECORD_BACKLOG_MB", 1536),
        session_cap: var("KELVAROQ_RECORD_TOGGLE_GB", 40u64).max(1) << 30,
    };
    let watched: Vec<String> =
        c.watch.iter().map(|w| format!("{}{}", w.prefix, if w.textures { "" } else { ":c" })).collect();
    tracing::debug!(
        "pass recorder (KELVAROQ_RECORD): watching {}; the first {} executions of each a frame in full; {} frames kept, \
         ring {} MiB, at most {} texture copies and {} constant ranges ({} bytes each) a frame; flash detector {}; \
         {} saves at most, {} frames apart; toggle pool {} MiB in chunks of {} MiB, backlog {} MiB, {} GiB a session; \
         crop {}, depth textures {}; F8 starts and stops continuous recording",
        watched.join(", "),
        c.first,
        RING_KEPT_FRAMES,
        c.ring >> 20,
        c.copies,
        c.consts,
        CONSTANT_BYTES_MAX,
        if c.flash {
            format!(
                "on ({} rows, {} columns, a block jumps by more than {} from both neighbours that agree within {}, {} \
                 block(s))",
                FLASH_SAMPLE_ROWS, FLASH_BLOCK_COLUMNS, FLASH_LUMA_JUMP, FLASH_NEIGHBOUR_TOLERANCE, FLASH_MIN_BLOCKS
            )
        } else {
            "off".to_owned()
        },
        RING_SAVES_MAX,
        RING_SAVE_SPACING,
        c.pool >> 20,
        c.chunk >> 20,
        c.backlog >> 20,
        c.session_cap >> 30,
        c.crop.map_or_else(|| "none".to_owned(), |f| format!("{:?} (textures of {} texels or more a side)", f, CROP_MIN_SIDE)),
        if c.depth { "copied whole" } else { "left out" },
    );
    Some(c)
}

pub fn on() -> bool {
    load_settings().is_some()
}

fn watched(p: &HostPipeline) -> Option<(usize, bool)> {
    let c = load_settings()?;
    let mut found = None;
    let mut textures = false;
    for s in &p.stages {
        let hash = s.shader.hash.as_bytes();
        for (i, w) in c.watch.iter().enumerate() {
            if hash.len() >= w.prefix.len() && hash[..w.prefix.len()].eq_ignore_ascii_case(w.prefix.as_bytes()) {
                found.get_or_insert(i);
                textures |= w.textures;
            }
        }
    }
    found.map(|i| (i, textures))
}

mod at {
    pub(super) const PICKED_EXECUTIONS: usize = 0;
    pub(super) const FULL_EXECUTIONS: usize = 1;
    pub(super) const COUNTED_EXECUTIONS: usize = 2;
    pub(super) const TEXTURE_COPIES_MADE: usize = 3;
    pub(super) const TEXTURE_COPY_BYTES: usize = 4;
    pub(super) const CAP: usize = 5;
    pub(super) const REFUSED_NO_ROOM: usize = 6;
    pub(super) const REFUSED_WHILE_SAVING: usize = 7;
    pub(super) const REFUSED_NO_USE: usize = 8;
    pub(super) const REFUSED_KIND: usize = 9;
    pub(super) const REFUSED_DROPPED: usize = 10;
    pub(super) const INPUT_REUSED: usize = 11;
    pub(super) const ASSET_REUSED: usize = 12;
    pub(super) const CONSTANT_RANGES: usize = 13;
    pub(super) const CONSTANTS_OVER_BUDGET: usize = 14;
    pub(super) const CONSTANTS_TRUNCATED: usize = 15;
    pub(super) const GPU_CONSTANTS: usize = 16;
    pub(super) const GPU_CONSTANTS_MISSING: usize = 17;
    pub(super) const UNSUBMITTED_DROPPED: usize = 18;
    pub(super) const FLASH_ROWS_READ: usize = 19;
    pub(super) const FLASH_SLOTS_BUSY: usize = 20;
    pub(super) const TOGGLE_FRAMES_CLOSED: usize = 21;
    pub(super) const TOGGLE_FRAMES_DROPPED: usize = 22;
    pub(super) const WRITER_QUEUED_BYTES: usize = 23;
    pub(super) const WRITER_WRITTEN_BYTES: usize = 24;
    pub(super) const POOL_COPIES_LOST: usize = 25;
    pub(super) const RING_BYTES_USED: usize = 26;
    pub(super) const N: usize = 27;
}

static REPORT_COUNTERS: kelvaroq_tracy::Counters<{ at::N }> = kelvaroq_tracy::Counters::new();
static SAVE_TRIGGER_TOTALS: kelvaroq_tracy::Counters<3> = kelvaroq_tracy::Counters::new();
static WRITER_BACKLOG_BYTES: AtomicU64 = AtomicU64::new(0);
static FLASH_BEST_SCORE: AtomicU32 = AtomicU32::new(0);

fn add(i: usize, n: u64) {
    REPORT_COUNTERS.add(i, n);
}

#[derive(Clone, Copy)]
enum CopyDestination {
    Ring { pos: u64, len: u64 },
    Pool { chunk: usize, offset: u64 },
}

enum CopyOutcome {
    Copied(CopyDestination),
    Same(u64, String),
    Refused(&'static str),
}

struct TextureCopy {
    role: &'static str,
    place: String,
    resource: usize,
    host: usize,
    format: u32,
    footprint: u32,
    size: [u32; 3],
    boxed: [u32; 4],
    pitch: u32,
    rows: u32,
    state: u32,
    outcome: CopyOutcome,
}

impl TextureCopy {
    fn tail(&self, exec: u64) -> String {
        format!("e{exec}-{}-{}.prb", self.role, sanitize_file_word(&self.place))
    }

    fn build_prb_header(&self) -> [u32; 5] {
        [self.boxed[2], self.boxed[3], self.footprint, self.pitch, self.rows]
    }
}

struct ConstantRange {
    place: String,
    address: u64,
    size: u32,
    view: u32,
    bind: Vec<u8>,
    submit: Option<Vec<u8>>,
    card: Result<CopyDestination, &'static str>,
}

struct RecordedExecution {
    id: u64,
    program: String,
    what: String,
    list: u64,
    pos: u32,
    record_frame: u64,
    toggle: bool,
    submission: u64,
    in_submission: u32,
    frame: u64,
    full: bool,
    copies: Vec<TextureCopy>,
    consts: Vec<ConstantRange>,
}

#[derive(Default)]
struct FrameRecord {
    frame: u64,
    flips: Vec<u64>,
    present: Option<u64>,
    host_present: Option<u64>,
    execs: Vec<RecordedExecution>,
    counted: Vec<(String, u64, u64, u64)>,
}

#[derive(Default)]
struct FrameRecords {
    ring: VecDeque<FrameRecord>,
    toggle: VecDeque<FrameRecord>,
}

fn find_frame_record(frames: &mut VecDeque<FrameRecord>, frame: u64) -> &mut FrameRecord {
    let at = match frames.iter().rposition(|f| f.frame == frame) {
        Some(at) => at,
        None => {
            let at = frames.iter().rposition(|f| f.frame < frame).map_or(0, |i| i + 1);
            frames.insert(at, FrameRecord { frame, ..FrameRecord::default() });
            at
        }
    };
    &mut frames[at]
}

static FRAME_RECORDS: Mutex<FrameRecords> = Mutex::new(FrameRecords { ring: VecDeque::new(), toggle: VecDeque::new() });
static UNSUBMITTED_EXECUTIONS: Mutex<Option<HashMap<u64, Vec<RecordedExecution>>>> = Mutex::new(None);
static NEXT_EXECUTION_ID: AtomicU64 = AtomicU64::new(1);
static FULL_EXECUTIONS_PER_PICK: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());

fn lock_ignoring_poison<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct CopyRing {
    buffer: ID3D12Resource,
    cap: u64,
    head: u64,
}

struct Entry {
    offset: u64,
    len: u64,
    record_frame: u64,
    tail: String,
    head: Option<[u32; 5]>,
    ordinal: Option<u64>,
    path: Option<PathBuf>,
    dropped: bool,
}

struct ReadbackChunk {
    buffer: ID3D12Resource,
    used: u64,
    busy: bool,
    sealed: Option<u64>,
    writing: bool,
    entries: Vec<Entry>,
}

#[derive(Default)]
struct CopyPlacement {
    frame: u64,
    copies: u32,
    consts: u32,
    inputs: HashMap<usize, (u64, String)>,
    ring: Option<CopyRing>,
    ring_failed: bool,
    frozen: bool,
    chunks: Vec<ReadbackChunk>,
    current: Option<usize>,
    dropped_now: bool,
    dropped: Vec<u64>,
    assets: HashMap<(usize, usize), (u64, String)>,
}

static COPY_PLACEMENT: Mutex<Option<CopyPlacement>> = Mutex::new(None);

fn access_placement<R>(f: impl FnOnce(&mut CopyPlacement) -> R) -> R {
    let mut a = lock_ignoring_poison(&COPY_PLACEMENT);
    f(a.get_or_insert_with(CopyPlacement::default))
}

fn advance_budget_frame(a: &mut CopyPlacement, frame: u64) {
    if frame <= a.frame {
        return;
    }
    a.frame = frame;
    a.copies = 0;
    a.consts = 0;
    a.inputs.clear();
    a.dropped_now = false;
    seal_chunk(a);
}

fn seal_chunk(a: &mut CopyPlacement) {
    if let Some(c) = a.current.take() {
        a.chunks[c].sealed = Some(crate::submission::queue::presented());
    }
}

fn buffer(kind: D3D12_HEAP_TYPE, size: u64, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.ok()?;
    made.inspect(|b| crate::memory::host_pools::committed(crate::memory::host_pools::Pool::Diagnostics, &heap, b))
}

fn place_copy(
    a: &mut CopyPlacement,
    len: u64,
    record_frame: u64,
    tail: String,
    head: Option<[u32; 5]>,
) -> Result<(ID3D12Resource, u64, CopyDestination), &'static str> {
    let c = load_settings().ok_or("off")?;
    if a.frozen {
        return Err("the ring was being saved");
    }
    if TOGGLE_MODE_ON.load(Relaxed) {
        if a.dropped_now {
            return Err("the frame's copies were dropped");
        }
        if len > c.chunk {
            return Err("larger than a chunk of the pool");
        }
        let waiting: u64 = a.chunks.iter().filter(|ch| ch.busy && ch.sealed.is_some()).map(|ch| ch.used).sum();
        let fits = a.current.is_some_and(|i| a.chunks[i].used.next_multiple_of(FOOTPRINT_ALIGNMENT) + len <= c.chunk);
        let behind = waiting + WRITER_BACKLOG_BYTES.load(Relaxed) > c.backlog;
        if !fits {
            seal_chunk(a);
            let free = if behind { None } else { a.chunks.iter().position(|ch| !ch.busy) };
            match free {
                Some(i) => {
                    a.chunks[i].busy = true;
                    a.chunks[i].used = 0;
                    a.current = Some(i);
                }
                None => {
                    drop_toggle_frame(a, record_frame);
                    return Err(if behind { "the writer was behind" } else { "the pool was empty" });
                }
            }
        } else if behind {
            drop_toggle_frame(a, record_frame);
            return Err("the writer was behind");
        }
        let i = a.current.ok_or("no chunk")?;
        let ch = &mut a.chunks[i];
        let offset = ch.used.next_multiple_of(FOOTPRINT_ALIGNMENT);
        ch.used = offset + len;
        ch.entries.push(Entry { offset, len, record_frame, tail, head, ordinal: None, path: None, dropped: false });
        return Ok((ch.buffer.clone(), offset, CopyDestination::Pool { chunk: i, offset }));
    }
    if a.ring.is_none() && !a.ring_failed {
        a.ring = buffer(D3D12_HEAP_TYPE_DEFAULT, c.ring, D3D12_RESOURCE_STATE_COMMON).map(|buffer| CopyRing { buffer, cap: c.ring, head: 0 });
        a.ring_failed = a.ring.is_none();
        if a.ring_failed {
            tracing::warn!("pass recorder: no ring of {} MiB on the card; nothing is recorded into it", c.ring >> 20);
        }
    }
    let ring = a.ring.as_mut().ok_or("no ring")?;
    if len > ring.cap / 2 {
        return Err("larger than half the ring");
    }
    let mut pos = ring.head.next_multiple_of(FOOTPRINT_ALIGNMENT);
    if pos % ring.cap + len > ring.cap {
        pos = pos.next_multiple_of(ring.cap);
    }
    ring.head = pos + len;
    add(at::RING_BYTES_USED, len);
    Ok((ring.buffer.clone(), pos % ring.cap, CopyDestination::Ring { pos, len }))
}

fn drop_toggle_frame(a: &mut CopyPlacement, record_frame: u64) {
    a.dropped_now = true;
    if !a.dropped.contains(&record_frame) {
        a.dropped.push(record_frame);
        add(at::TOGGLE_FRAMES_DROPPED, 1);
    }
    for ch in a.chunks.iter_mut().filter(|ch| ch.busy) {
        for e in ch.entries.iter_mut().filter(|e| e.record_frame == record_frame) {
            e.dropped = true;
        }
    }
}

pub(crate) struct NamedView {
    pub(crate) stage: &'static str,
    pub(crate) slot: u8,
    pub(crate) entry: u32,
    pub(crate) view: View,
}

pub(crate) struct ExecutionToken {
    list: u64,
    id: u64,
    record_frame: u64,
    outputs: Vec<(Arc<crate::textures::resource::HostTexture>, String, usize)>,
}

fn find_view_texture(view: &View) -> Option<(usize, bool)> {
    let placed = crate::submission::descriptor::host::placed_texture(view);
    let view = placed.as_ref().unwrap_or(view);
    let texture = |r: &usize| crate::textures::resource::buffer_bytes(*r as This).is_none();
    match view {
        View::Shader(r, _) if texture(r) => Some((*r, false)),
        View::Unordered(r, _, _) if texture(r) => Some((*r, true)),
        _ => None,
    }
}

fn resolve_host_texture(resource: usize, uav: bool) -> Option<Arc<crate::textures::resource::HostTexture>> {
    const ALLOW_DEPTH_STENCIL_BIT: u32 = 0x2;
    let copy = crate::textures::resource::host_copy_made(resource as This)?;
    if uav
        && copy.flags() & ALLOW_DEPTH_STENCIL_BIT != 0
        && let Some((_, Some(twin))) = crate::textures::resource::host_side(resource as This)
    {
        return Some(twin.colour.clone());
    }
    Some(copy)
}

pub(crate) fn record_execution_inputs(
    list: &HostList,
    p: &HostPipeline,
    what: impl FnOnce() -> String,
    views: impl FnOnce() -> Vec<NamedView>,
    targets: &[usize],
    depth: Option<(usize, bool)>,
) -> Option<ExecutionToken> {
    let c = load_settings()?;
    let (entry, textures) = watched(p)?;
    add(at::PICKED_EXECUTIONS, 1);
    let record_frame = crate::submission::queue::presented() + 1;
    let full = {
        let mut firsts = lock_ignoring_poison(&FULL_EXECUTIONS_PER_PICK);
        if firsts.len() < c.watch.len() {
            firsts.resize(c.watch.len(), (0, 0));
        }
        let f = &mut firsts[entry];
        if f.0 < record_frame {
            *f = (record_frame, 0);
        }
        f.1 += 1;
        f.1 <= c.first
    };
    let id = NEXT_EXECUTION_ID.fetch_add(1, Relaxed);
    let list_id = list.id();
    let program = p.stages.iter().map(|s| format!("{}:{}", s.shader.stage, s.shader.hash)).collect::<Vec<_>>().join(",");
    let toggle = TOGGLE_MODE_ON.load(Relaxed);
    let mut exec = RecordedExecution {
        id,
        program,
        what: what(),
        list: list_id,
        pos: 0,
        record_frame,
        toggle,
        submission: 0,
        in_submission: 0,
        frame: 0,
        full,
        copies: Vec::new(),
        consts: Vec::new(),
    };
    let mut outputs = Vec::new();
    if full {
        add(at::FULL_EXECUTIONS, 1);
        let named = views();
        let mut waited = false;
        let mut seen: Vec<(u64, u32)> = Vec::new();
        for n in &named {
            if let View::Constant(address, size) = n.view
                && !seen.contains(&(address, size))
            {
                seen.push((address, size));
                let place = format!("{} t{}+{} cbv", n.stage, n.slot, n.entry);
                keep_constant_range(list, c, &mut exec, place, address, size, &mut waited);
            }
        }
        if waited {
            crate::submission::barriers::wait(list, crate::submission::barriers::Wait::CopyAfter);
        }
        if textures {
            let mut inputs: Vec<(Arc<crate::textures::resource::HostTexture>, String, usize)> = Vec::new();
            let named_twice = |list: &[(Arc<crate::textures::resource::HostTexture>, String, usize)], tex: &Arc<crate::textures::resource::HostTexture>| {
                list.iter().any(|t| Arc::ptr_eq(&t.0, tex))
            };
            for n in &named {
                let Some((resource, uav)) = find_view_texture(&n.view) else { continue };
                let Some(tex) = resolve_host_texture(resource, uav) else { continue };
                let place = format!("{} t{}+{} {}", n.stage, n.slot, n.entry, if uav { "uav" } else { "srv" });
                if !named_twice(&inputs, &tex) {
                    inputs.push((tex.clone(), place.clone(), resource));
                }
                if uav && !named_twice(&outputs, &tex) {
                    outputs.push((tex, place, resource));
                }
            }
            for (i, &t) in targets.iter().enumerate().filter(|(_, t)| **t != 0) {
                if let Some(tex) = crate::textures::resource::host_copy_made(t as This) {
                    outputs.push((tex, format!("target {i}"), t));
                }
            }
            if let Some((d, written)) = depth.filter(|d| d.0 != 0)
                && let Some(tex) = crate::textures::resource::host_copy_made(d as This)
            {
                if written {
                    outputs.push((tex, "depth".to_owned(), d));
                } else {
                    inputs.push((tex, "depth (tested)".to_owned(), d));
                }
            }
            for (tex, place, resource) in inputs {
                let copy = texture(list, c, &tex, "in", place, resource, id, record_frame);
                exec.copies.push(copy);
            }
        }
    } else {
        add(at::COUNTED_EXECUTIONS, 1);
    }
    let mut pending = lock_ignoring_poison(&UNSUBMITTED_EXECUTIONS);
    let execs = pending.get_or_insert_with(HashMap::new).entry(list_id).or_default();
    exec.pos = execs.len() as u32;
    execs.push(exec);
    drop(pending);
    Some(ExecutionToken { list: list_id, id, record_frame, outputs })
}

pub(crate) fn clear(list: &HostList, resource: usize, what: impl FnOnce() -> String) {
    if load_settings().is_none() {
        return;
    }
    let list_id = list.id();
    let mut exec = RecordedExecution {
        id: NEXT_EXECUTION_ID.fetch_add(1, Relaxed),
        program: format!("clear:{resource:#x}"),
        what: what(),
        list: list_id,
        pos: 0,
        record_frame: crate::submission::queue::presented() + 1,
        toggle: TOGGLE_MODE_ON.load(Relaxed),
        submission: 0,
        in_submission: 0,
        frame: 0,
        full: true,
        copies: Vec::new(),
        consts: Vec::new(),
    };
    let mut pending = lock_ignoring_poison(&UNSUBMITTED_EXECUTIONS);
    let execs = pending.get_or_insert_with(HashMap::new).entry(list_id).or_default();
    exec.pos = execs.len() as u32;
    execs.push(exec);
}

pub(crate) fn record_execution_outputs(list: &HostList, token: Option<ExecutionToken>) {
    let Some(token) = token else { return };
    let Some(c) = load_settings() else { return };
    if token.outputs.is_empty() {
        return;
    }
    let copies: Vec<TextureCopy> = token
        .outputs
        .iter()
        .map(|(tex, place, resource)| texture(list, c, tex, "out", place.clone(), *resource, token.id, token.record_frame))
        .collect();
    let mut pending = lock_ignoring_poison(&UNSUBMITTED_EXECUTIONS);
    if let Some(e) = pending.as_mut().and_then(|p| p.get_mut(&token.list)).and_then(|v| v.iter_mut().rev().find(|e| e.id == token.id)) {
        e.copies.extend(copies);
    }
}

fn sanitize_file_word(place: &str) -> String {
    place.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect()
}

fn is_block_compressed(format: u32) -> bool {
    matches!(format, 70..=84 | 94..=99)
}

fn compute_crop_box(c: &Config, w: u32, h: u32, block: bool, depth_stencil: bool) -> [u32; 4] {
    let Some(f) = c.crop else { return [0, 0, w, h] };
    if depth_stencil || w < CROP_MIN_SIDE || h < CROP_MIN_SIDE {
        return [0, 0, w, h];
    }
    let mut x = ((f[0] * w as f32) as u32).min(w - 1);
    let mut y = ((f[1] * h as f32) as u32).min(h - 1);
    let mut bw = ((f[2] * w as f32).ceil() as u32).clamp(1, w - x);
    let mut bh = ((f[3] * h as f32).ceil() as u32).clamp(1, h - y);
    if block {
        x &= !3;
        y &= !3;
        bw = bw.next_multiple_of(4).min(w - x);
        bh = bh.next_multiple_of(4).min(h - y);
    }
    [x, y, bw, bh]
}

#[allow(clippy::too_many_arguments)]
fn texture(
    list: &HostList,
    c: &Config,
    tex: &Arc<crate::textures::resource::HostTexture>,
    role: &'static str,
    place: String,
    resource: usize,
    exec: u64,
    record_frame: u64,
) -> TextureCopy {
    let host = Arc::as_ptr(tex) as usize;
    let d = unsafe { tex.texture.GetDesc() };
    let three = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D;
    let depth = if three { u32::from(d.DepthOrArraySize) } else { 1 };
    let mut copy = TextureCopy {
        role,
        place,
        resource,
        host,
        format: d.Format.0 as u32,
        footprint: 0,
        size: [d.Width as u32, d.Height, u32::from(d.DepthOrArraySize)],
        boxed: [0, 0, d.Width as u32, d.Height],
        pitch: 0,
        rows: 0,
        state: 0,
        outcome: CopyOutcome::Refused("not copied"),
    };
    let refuse = |mut copy: TextureCopy, why: &'static str, counter: usize| {
        add(counter, 1);
        copy.outcome = CopyOutcome::Refused(why);
        copy
    };
    if d.SampleDesc.Count > 1 || d.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        return refuse(copy, "multisampled or a buffer", at::REFUSED_KIND);
    }
    let Some(state) = list.last_use(tex) else {
        return refuse(copy, "the list has no use of it", at::REFUSED_NO_USE);
    };
    copy.state = state;
    let toggle = TOGGLE_MODE_ON.load(Relaxed);
    let asset = toggle && tex.title_written();
    {
        let earlier = access_placement(|a| {
            advance_budget_frame(a, record_frame);
            if asset && let Some(s) = a.assets.get(&(resource, host)) {
                return Some((s.clone(), true));
            }
            if role == "in" && let Some(s) = a.inputs.get(&host) {
                return Some((s.clone(), false));
            }
            None
        });
        if let Some(((e, p), was_asset)) = earlier {
            add(if was_asset { at::ASSET_REUSED } else { at::INPUT_REUSED }, 1);
            copy.outcome = CopyOutcome::Same(e, p);
            return copy;
        }
    }
    const ALLOW_DEPTH_STENCIL_BIT: u32 = 0x2;
    let depth_stencil = d.Flags.0 as u32 & ALLOW_DEPTH_STENCIL_BIT != 0;
    if depth_stencil && !c.depth {
        return refuse(copy, "depth textures are left out", at::REFUSED_KIND);
    }
    copy.boxed = compute_crop_box(c, d.Width as u32, d.Height, is_block_compressed(copy.format), depth_stencil);
    let whole = copy.boxed == [0, 0, d.Width as u32, d.Height];
    let Some(host_device) = crate::host::host() else {
        return refuse(copy, "no host", at::REFUSED_KIND);
    };
    let shape = D3D12_RESOURCE_DESC {
        Width: u64::from(copy.boxed[2]),
        Height: copy.boxed[3],
        DepthOrArraySize: if three { d.DepthOrArraySize } else { 1 },
        MipLevels: 1,
        Alignment: 0,
        ..d
    };
    let mut fp = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    let mut rows = 0u32;
    let mut row_bytes = 0u64;
    let mut total = 0u64;
    unsafe {
        host_device.device.GetCopyableFootprints(&shape, 0, 1, 0, Some(&mut fp), Some(&mut rows), Some(&mut row_bytes), Some(&mut total))
    };
    if total == 0 || total == u64::MAX || rows == 0 {
        return refuse(copy, "no footprint", at::REFUSED_KIND);
    }
    copy.footprint = fp.Footprint.Format.0 as u32;
    copy.pitch = fp.Footprint.RowPitch;
    copy.rows = rows * depth;
    let len = u64::from(copy.pitch) * u64::from(copy.rows);
    let tail = copy.tail(exec);
    let header = copy.build_prb_header();
    let got = access_placement(|a| {
        advance_budget_frame(a, record_frame);
        if a.copies >= c.copies {
            return Err(("the frame's copies were at the cap", at::CAP));
        }
        let got = place_copy(a, len, record_frame, tail, Some(header)).map_err(|why| {
            let counter = match why {
                "the ring was being saved" => at::REFUSED_WHILE_SAVING,
                "the frame's copies were dropped" | "the writer was behind" | "the pool was empty" => at::REFUSED_DROPPED,
                _ => at::REFUSED_NO_ROOM,
            };
            (why, counter)
        })?;
        a.copies += 1;
        if role == "in" {
            a.inputs.insert(host, (exec, copy.place.clone()));
        } else {
            a.inputs.remove(&host);
        }
        if asset {
            a.assets.insert((resource, host), (exec, copy.place.clone()));
        }
        Ok(got)
    });
    let (into, offset, dest) = match got {
        Ok(got) => got,
        Err((why, counter)) => return refuse(copy, why, counter),
    };
    fp.Offset = offset;
    let boxed = D3D12_BOX {
        left: copy.boxed[0],
        top: copy.boxed[1],
        front: 0,
        right: copy.boxed[0] + copy.boxed[2],
        bottom: copy.boxed[1] + copy.boxed[3],
        back: depth,
    };
    let l = &list.list;
    let moved = crate::submission::barriers::read_first(&tex.texture, state, depth_stencil);
    unsafe {
        if let Some([read, _]) = &moved {
            crate::submission::barriers::record_textures(l, std::slice::from_ref(read));
        }
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&into),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: fp },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&tex.texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let source_box = if whole { None } else { Some(&boxed as *const D3D12_BOX) };
        l.CopyTextureRegion(&to, 0, 0, 0, &from, source_box);
        if let Some([_, back]) = &moved {
            crate::submission::barriers::record_textures(l, std::slice::from_ref(back));
        }
    }
    add(at::TEXTURE_COPIES_MADE, 1);
    add(at::TEXTURE_COPY_BYTES, len);
    copy.outcome = CopyOutcome::Copied(dest);
    copy
}

fn keep_constant_range(list: &HostList, c: &Config, exec: &mut RecordedExecution, place: String, address: u64, size: u32, waited: &mut bool) {
    let fits = access_placement(|a| {
        advance_budget_frame(a, exec.record_frame);
        if a.consts >= c.consts {
            return false;
        }
        a.consts += 1;
        true
    });
    if !fits {
        add(at::CONSTANTS_OVER_BUDGET, 1);
        return;
    }
    add(at::CONSTANT_RANGES, 1);
    let kept = size.min(CONSTANT_BYTES_MAX);
    add(at::CONSTANTS_TRUNCATED, u64::from(kept < size));
    let mut bind = vec![0u8; kept as usize];
    if !crate::host::read_title(address as *const u8, &mut bind) {
        bind.clear();
    }
    let k = exec.consts.len();
    let card = copy_gpu_constants(list, exec, k, address, kept, waited);
    match &card {
        Ok(_) => add(at::GPU_CONSTANTS, 1),
        Err(_) => add(at::GPU_CONSTANTS_MISSING, 1),
    }
    exec.consts.push(ConstantRange { place, address, size: kept, view: size, bind, submit: None, card });
}

fn copy_gpu_constants(list: &HostList, exec: &RecordedExecution, k: usize, address: u64, len: u32, waited: &mut bool) -> Result<CopyDestination, &'static str> {
    if len == 0 {
        return Err("no bytes");
    }
    let shadow = crate::memory::fed_heap::holding(address, u64::from(len)).ok_or("not in the fed heap")?;
    let offset = shadow.offset_in(address).ok_or("not in the fed heap's card buffer")?;
    if shadow.left(address) < u64::from(len) {
        return Err("past the fed heap's card buffer");
    }
    let tail = format!("e{}-c{k}-card.bin", exec.id);
    let (into, at, dest) = access_placement(|a| place_copy(a, u64::from(len), exec.record_frame, tail, None))?;
    if !*waited {
        crate::submission::barriers::wait(list, crate::submission::barriers::Wait::Dump);
        *waited = true;
    }
    unsafe { list.list.CopyBufferRegion(&into, at, &shadow.buffer, offset, u64::from(len)) };
    Ok(dest)
}

static CURRENT_SUBMISSION_LISTS: Mutex<(u64, u32)> = Mutex::new((0, 0));

pub(crate) fn stamp_submitted_list(list: &HostList) {
    if !on() {
        return;
    }
    let ordinal = crate::host::started();
    let in_submission = {
        let mut s = lock_ignoring_poison(&CURRENT_SUBMISSION_LISTS);
        if s.0 != ordinal {
            *s = (ordinal, 0);
        }
        s.1 += 1;
        s.1 - 1
    };
    let Some(mut execs) = lock_ignoring_poison(&UNSUBMITTED_EXECUTIONS).as_mut().and_then(|p| p.remove(&list.id())) else {
        return;
    };
    let frame = crate::submission::queue::presented() + 1;
    let folder = query_session_folder();
    for e in &mut execs {
        e.submission = ordinal;
        e.in_submission = in_submission;
        e.frame = frame;
        for k in &mut e.consts {
            let mut now = vec![0u8; k.size as usize];
            k.submit = crate::host::read_title(k.address as *const u8, &mut now).then_some(now);
        }
        e.toggle &= folder.is_some();
    }
    if let Some(folder) = &folder {
        access_placement(|a| {
            let mut set = |dest: &CopyDestination| {
                if let CopyDestination::Pool { chunk, offset, .. } = *dest
                    && let Some(entry) = a.chunks.get_mut(chunk).and_then(|ch| ch.entries.iter_mut().find(|e| e.offset == offset))
                {
                    entry.ordinal = Some(ordinal);
                    entry.path = Some(folder.join(format!("f{frame}-{}", entry.tail)));
                }
            };
            for e in &execs {
                for t in &e.copies {
                    if let CopyOutcome::Copied(d) = &t.outcome {
                        set(d);
                    }
                }
                for k in &e.consts {
                    if let Ok(d) = &k.card {
                        set(d);
                    }
                }
            }
        });
    }
    let keep = RING_KEPT_FRAMES;
    let mut frames = lock_ignoring_poison(&FRAME_RECORDS);
    for e in execs {
        let into = if e.toggle { &mut frames.toggle } else { &mut frames.ring };
        let f = find_frame_record(into, frame);
        if e.full {
            f.execs.push(e);
        } else {
            match f.counted.iter_mut().find(|c| c.0 == e.program) {
                Some(c) => {
                    c.1 += 1;
                    c.3 = ordinal;
                }
                None => f.counted.push((e.program, 1, ordinal, ordinal)),
            }
        }
    }
    while frames.ring.len() > keep + 1 {
        frames.ring.pop_front();
    }
}

pub(crate) fn flip() {
    if !on() {
        return;
    }
    let ordinal = crate::host::started();
    let frame = crate::submission::queue::presented() + 1;
    let mut frames = lock_ignoring_poison(&FRAME_RECORDS);
    let into = if TOGGLE_MODE_ON.load(Relaxed) { &mut frames.toggle } else { &mut frames.ring };
    find_frame_record(into, frame).flips.push(ordinal);
}

static GUEST_PRESENT_SUBMISSION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn mark_present_start() {
    if on() {
        GUEST_PRESENT_SUBMISSION.store(crate::host::started(), Relaxed);
    }
}

static TOGGLE_KEY_PRESSED: AtomicBool = AtomicBool::new(false);
static TOGGLE_MODE_ON: AtomicBool = AtomicBool::new(false);

pub fn key() {
    TOGGLE_KEY_PRESSED.store(true, Relaxed);
}

struct RingSaveBudget {
    written: u32,
    armed_at: u64,
}

static RING_SAVE_BUDGET: Mutex<RingSaveBudget> = Mutex::new(RingSaveBudget { written: 0, armed_at: 0 });

pub(crate) fn close_presented_frame(frame: u64) {
    let Some(c) = load_settings() else { return };
    let host_present = crate::host::started();
    {
        let mut frames = lock_ignoring_poison(&FRAME_RECORDS);
        let into = if TOGGLE_MODE_ON.load(Relaxed) { &mut frames.toggle } else { &mut frames.ring };
        let f = find_frame_record(into, frame);
        f.present = Some(GUEST_PRESENT_SUBMISSION.load(Relaxed));
        f.host_present = Some(host_present);
        while frames.ring.len() > RING_KEPT_FRAMES + 1 {
            frames.ring.pop_front();
        }
    }
    {
        let mut pending = lock_ignoring_poison(&UNSUBMITTED_EXECUTIONS);
        if let Some(p) = pending.as_mut() {
            let mut lost = 0;
            p.retain(|_, v| {
                let old = v.last().is_none_or(|e| e.record_frame + ABANDON_AFTER_FRAMES < frame);
                lost += if old { v.len() as u64 } else { 0 };
                !old
            });
            add(at::UNSUBMITTED_DROPPED, lost);
        }
    }
    if TOGGLE_KEY_PRESSED.swap(false, Relaxed) {
        if TOGGLE_MODE_ON.load(Relaxed) {
            stop_toggle_session(frame, "F8");
        } else {
            start_toggle_session(c, frame);
        }
    }
    let flash = if c.flash { poll_flash_detector() } else { None };
    if let Some((at_frame, blocks, score)) = flash {
        SAVE_TRIGGER_TOTALS.add(0, 1);
        trigger_ring_save(frame, format!("a flash in frame {at_frame} ({blocks} blocks, score {score:.3}), found at the present of frame {frame}"), at_frame);
    }
    if TOGGLE_MODE_ON.load(Relaxed) {
        flush_toggle_frames(frame);
        let written = TOGGLE_SESSION_BYTES.load(Relaxed);
        if written > c.session_cap {
            stop_toggle_session(frame, "the session's bytes on disk reached KELVAROQ_RECORD_TOGGLE_GB");
        }
    }
}

fn trigger_ring_save(frame: u64, why: String, named: u64) {
    let allowed = {
        let mut s = lock_ignoring_poison(&RING_SAVE_BUDGET);
        let ok = !TOGGLE_MODE_ON.load(Relaxed) && s.written < RING_SAVES_MAX && frame >= s.armed_at;
        if ok {
            s.written += 1;
            s.armed_at = frame + RING_SAVE_SPACING;
        }
        ok.then_some(s.written)
    };
    match allowed {
        Some(n) => save_ring(frame, named, n, &why),
        None => {
            if SAVE_TRIGGER_TOTALS.bump(1) < 16 {
                tracing::debug!("pass recorder: {why}; not saved (no saves left, not re-armed, or continuous recording on)");
            }
        }
    }
}

fn resolve_output_root() -> PathBuf {
    crate::diag::capture::capture_folder()
        .cloned()
        .or_else(|| std::env::var_os("KELVAROQ_DATA_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

enum Job {
    Write(PathBuf, Option<[u32; 5]>, Vec<u8>),
    Append(PathBuf, String),
}

fn open_writer_channel() -> &'static Mutex<std::sync::mpsc::Sender<Job>> {
    static WRITER_CHANNEL: OnceLock<Mutex<std::sync::mpsc::Sender<Job>>> = OnceLock::new();
    WRITER_CHANNEL.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new().name("pass recorder".into()).spawn(move || run_writer(&receive));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "pass recorder: no writer thread; nothing is saved");
        }
        Mutex::new(send)
    })
}

fn send(job: Job) {
    let bytes = match &job {
        Job::Write(_, _, b) => b.len() as u64,
        Job::Append(_, t) => t.len() as u64,
    };
    WRITER_BACKLOG_BYTES.fetch_add(bytes, Relaxed);
    add(at::WRITER_QUEUED_BYTES, bytes);
    if lock_ignoring_poison(open_writer_channel()).send(job).is_err() {
        WRITER_BACKLOG_BYTES.fetch_sub(bytes, Relaxed);
    }
}

fn write_record_file(path: &Path, head: Option<[u32; 5]>, bytes: &[u8]) -> u64 {
    use std::io::Write;
    let made = std::fs::File::create(path).and_then(|mut f| {
        if let Some(h) = head {
            f.write_all(b"PRB1")?;
            for w in h {
                f.write_all(&w.to_le_bytes())?;
            }
        }
        f.write_all(bytes)
    });
    match made {
        Ok(()) => {
            let n = bytes.len() as u64 + if head.is_some() { 24 } else { 0 };
            add(at::WRITER_WRITTEN_BYTES, n);
            TOGGLE_SESSION_BYTES.fetch_add(n, Relaxed);
            n
        }
        Err(e) => {
            static WRITE_FAILURES_LOGGED: AtomicU32 = AtomicU32::new(0);
            if WRITE_FAILURES_LOGGED.fetch_add(1, Relaxed) < 8 {
                tracing::warn!(error = %e, path = %path.display(), "pass recorder: a file was not written");
            }
            0
        }
    }
}

fn append_text(path: &Path, text: &str) {
    use std::io::Write;
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(text.as_bytes()));
}

fn run_writer(receive: &std::sync::mpsc::Receiver<Job>) {
    let run = |job: Job| match job {
        Job::Write(path, head, bytes) => {
            write_record_file(&path, head, &bytes);
            WRITER_BACKLOG_BYTES.fetch_sub(bytes.len() as u64, Relaxed);
        }
        Job::Append(path, text) => {
            append_text(&path, &text);
            WRITER_BACKLOG_BYTES.fetch_sub(text.len() as u64, Relaxed);
        }
    };
    loop {
        match receive.recv_timeout(std::time::Duration::from_millis(4)) {
            Ok(job) => {
                run(job);
                while let Ok(job) = receive.try_recv() {
                    run(job);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        write_ready_chunks();
    }
}

fn write_ready_chunks() {
    use std::fmt::Write;
    static NEXT_PACK_NUMBER: AtomicU64 = AtomicU64::new(0);
    let finished = crate::host::finished();
    let now = crate::submission::queue::presented();
    let ready: Vec<(usize, ID3D12Resource, u64, Vec<Entry>)> = access_placement(|a| {
        let mut ready = Vec::new();
        for (i, ch) in a.chunks.iter_mut().enumerate() {
            let Some(sealed) = ch.sealed else { continue };
            if !ch.busy || ch.writing {
                continue;
            }
            let given_up = now > sealed + ABANDON_AFTER_FRAMES;
            let done = ch.entries.iter().all(|e| e.ordinal.map_or(given_up, |o| o <= finished));
            if done {
                ch.writing = true;
                ready.push((i, ch.buffer.clone(), ch.used, std::mem::take(&mut ch.entries)));
            }
        }
        ready
    });
    for (i, buffer, used, entries) in ready {
        let mut data = std::ptr::null_mut();
        let range = D3D12_RANGE { Begin: 0, End: used as usize };
        let mapped = unsafe { buffer.Map(0, Some(&range), Some(&mut data)) }.is_ok() && !data.is_null();
        let pack = format!("pack-{}.bin", NEXT_PACK_NUMBER.fetch_add(1, Relaxed));
        let mut lines = String::new();
        let mut folder = None;
        for e in &entries {
            match (&e.path, mapped && !e.dropped && e.ordinal.is_some_and(|o| o <= finished)) {
                (Some(path), true) => {
                    let name = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    let _ = write!(lines, "{name} {pack} {} {}", e.offset, e.len);
                    for w in e.head.iter().flatten() {
                        let _ = write!(lines, " {w}");
                    }
                    lines.push('\n');
                    folder = folder.or(path.parent());
                }
                _ => add(at::POOL_COPIES_LOST, u64::from(!e.dropped)),
            }
        }
        if let Some(folder) = folder {
            let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), used as usize) };
            if write_record_file(&folder.join(&pack), None, bytes) > 0 {
                append_text(&folder.join("packs.txt"), &lines);
            }
        }
        if mapped {
            unsafe { buffer.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
        }
        access_placement(|a| {
            let ch = &mut a.chunks[i];
            (ch.used, ch.busy, ch.sealed, ch.writing) = (0, false, None, false);
        });
    }
}

struct RingSaver {
    list: HostList,
    staging: ID3D12Resource,
}

unsafe impl Send for RingSaver {}

static RING_SAVER: Mutex<Option<RingSaver>> = Mutex::new(None);

fn save_ring(frame: u64, named: u64, n: u32, why: &str) {
    let started = std::time::Instant::now();
    let frames: Vec<FrameRecord> = {
        let mut all = lock_ignoring_poison(&FRAME_RECORDS);
        let n = all.ring.iter().take_while(|f| f.frame <= frame).count();
        all.ring.drain(..n).collect()
    };
    let (ring, head, cap) = match access_placement(|a| {
        a.frozen = true;
        a.ring.as_ref().map(|r| (r.buffer.clone(), r.head, r.cap))
    }) {
        Some(r) => r,
        None => {
            access_placement(|a| a.frozen = false);
            tracing::debug!("pass recorder: {why}; nothing in the ring to save");
            return;
        }
    };
    let folder = resolve_output_root().join(format!("record-{named}-{n}"));
    if let Err(e) = std::fs::create_dir_all(&folder) {
        access_placement(|a| a.frozen = false);
        tracing::warn!(error = %e, folder = %folder.display(), "pass recorder: no folder for the save");
        return;
    }
    let mut reads: Vec<(u64, u64, PathBuf, Option<[u32; 5]>)> = Vec::new();
    let valid = |pos: u64| head <= pos + cap;
    for f in &frames {
        for e in &f.execs {
            for t in &e.copies {
                if let CopyOutcome::Copied(CopyDestination::Ring { pos, len }) = t.outcome
                    && valid(pos)
                {
                    reads.push((pos % cap, len, folder.join(format!("f{}-{}", e.frame, t.tail(e.id))), Some(t.build_prb_header())));
                }
            }
            for (k, c) in e.consts.iter().enumerate() {
                if let Ok(CopyDestination::Ring { pos, len }) = c.card
                    && valid(pos)
                {
                    reads.push((pos % cap, len, folder.join(format!("f{}-e{}-c{k}-card.bin", e.frame, e.id)), None));
                }
            }
        }
    }
    let total: u64 = reads.iter().map(|r| r.1).sum();
    let read = read_ring_back(&ring, &reads);
    access_placement(|a| a.frozen = false);
    let index = format_index(&frames, "ring save", why, Some((&|pos: u64| valid(pos)) as &dyn Fn(u64) -> bool), &[]);
    send(Job::Write(folder.join("index.txt"), None, index.into_bytes()));
    for f in &frames {
        write_constant_pack(&folder, f);
    }
    SAVE_TRIGGER_TOTALS.add(2, 1);
    tracing::debug!(
        "pass recorder: {why}: saved {} frames ({}..{}) to {}: {} of {} copies read back from the ring ({} MiB), the \
         title held {:.1} ms",
        frames.len(),
        frames.first().map_or(0, |f| f.frame),
        frames.last().map_or(0, |f| f.frame),
        folder.display(),
        read,
        reads.len(),
        total >> 20,
        started.elapsed().as_secs_f64() * 1e3,
    );
}

fn read_ring_back(ring: &ID3D12Resource, reads: &[(u64, u64, PathBuf, Option<[u32; 5]>)]) -> usize {
    let Some(host) = crate::host::host() else { return 0 };
    let mut saver = lock_ignoring_poison(&RING_SAVER);
    if saver.is_none() {
        let list = host.new_closed_list().ok();
        let staging = buffer(D3D12_HEAP_TYPE_READBACK, SAVE_READBACK_BYTES, D3D12_RESOURCE_STATE_COPY_DEST);
        if let (Some(list), Some(staging)) = (list, staging) {
            *saver = Some(RingSaver { list, staging });
        }
    }
    let Some(s) = saver.as_ref() else {
        tracing::warn!("pass recorder: no list or read-back buffer for a save");
        return 0;
    };
    let mut done = 0;
    let mut i = 0;
    while i < reads.len() {
        let mut end = i;
        let mut used = 0u64;
        while end < reads.len() && used.next_multiple_of(FOOTPRINT_ALIGNMENT) + reads[end].1 <= SAVE_READBACK_BYTES {
            used = used.next_multiple_of(FOOTPRINT_ALIGNMENT) + reads[end].1;
            end += 1;
        }
        let own = (end == i).then(|| buffer(D3D12_HEAP_TYPE_READBACK, reads[i].1, D3D12_RESOURCE_STATE_COPY_DEST)).flatten();
        if end == i {
            end = i + 1;
            if own.is_none() {
                i = end;
                continue;
            }
        }
        let into = own.as_ref().unwrap_or(&s.staging);
        s.list.reset();
        let mut at = Vec::with_capacity(end - i);
        let mut offset = 0u64;
        for r in &reads[i..end] {
            offset = offset.next_multiple_of(FOOTPRINT_ALIGNMENT);
            unsafe { s.list.list.CopyBufferRegion(into, offset, ring, r.0, r.1) };
            at.push(offset);
            offset += r.1;
        }
        s.list.close();
        host.execute(&[&s.list]);
        let mut data = std::ptr::null_mut();
        let range = D3D12_RANGE { Begin: 0, End: offset as usize };
        if unsafe { into.Map(0, Some(&range), Some(&mut data)) }.is_ok() && !data.is_null() {
            for (r, &o) in reads[i..end].iter().zip(&at) {
                let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(o as usize), r.1 as usize) }.to_vec();
                send(Job::Write(r.2.clone(), r.3, bytes));
                done += 1;
            }
            unsafe { into.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
        }
        i = end;
    }
    done
}

fn write_constant_pack(folder: &Path, f: &FrameRecord) {
    use std::fmt::Write;
    let pack = format!("f{}-consts.bin", f.frame);
    let (mut bytes, mut lines) = (Vec::new(), String::new());
    let mut put = |name: String, b: &[u8]| {
        let _ = writeln!(lines, "{name} {pack} {} {}", bytes.len(), b.len());
        bytes.extend_from_slice(b);
    };
    for e in &f.execs {
        for (k, c) in e.consts.iter().enumerate() {
            if !c.bind.is_empty() {
                put(format!("f{}-e{}-c{k}-bind.bin", e.frame, e.id), &c.bind);
            }
            if let Some(s) = &c.submit {
                put(format!("f{}-e{}-c{k}-submit.bin", e.frame, e.id), s);
            }
        }
    }
    if !bytes.is_empty() {
        send(Job::Write(folder.join(&pack), None, bytes));
        send(Job::Append(folder.join("packs.txt"), lines));
    }
}

fn format_index(frames: &[FrameRecord], kind: &str, why: &str, valid: Option<&dyn Fn(u64) -> bool>, dropped: &[u64]) -> String {
    use std::fmt::Write;
    let mut t = String::new();
    if !kind.is_empty() {
        let _ = writeln!(t, "# pass record: {kind}; {why}");
        let _ = writeln!(
            t,
            "# watched: {}",
            load_settings().map_or(String::new(), |c| c
                .watch
                .iter()
                .map(|w| format!("{}{}", w.prefix, if w.textures { "" } else { ":c" }))
                .collect::<Vec<_>>()
                .join(" "))
        );
        let _ = writeln!(
            t,
            "# lines: frame <n> flips <ordinals> present <ordinal> host-present <ordinal>; exec <id> frame <n> submission \
             <ordinal> list-in-submission <k> list <id> pos <p> recorded-at-frame <n> program <stage:hash,...> what <command> \
             (a clear by the title: program clear:<title resource>, what its value); \
             copy (file <name>|same-as exec <id> place <place>|refused <why>) role in|out place <place> resource <title> \
             host <host texture> format <texture format> footprint <format> size <w>x<h>x<d> box <x>,<y>,<w>,<h> pitch <p> \
             rows <r> state <hex>; constants place <place> address <hex> bytes <kept> view <size> bind <file|-> submission \
             <file|-> card (<file>|- <why>); counted <program> <count> submissions <first>..<last>"
        );
        let _ = writeln!(
            t,
            "# files: a name that is no file of the folder is a line of packs.txt: <name> <file> <first byte> <bytes>, and \
             for a texture <box w> <box h> <footprint format> <pitch> <rows>"
        );
    }
    let name = |e: &RecordedExecution, d: &CopyDestination, tail: String| -> String {
        let there = match (d, valid) {
            (CopyDestination::Ring { pos, .. }, Some(v)) => v(*pos),
            (CopyDestination::Pool { .. }, Some(_)) => false,
            _ => true,
        };
        let dropped_here = dropped.contains(&e.record_frame);
        if dropped_here {
            "- dropped (the frame's copies were dropped)".to_owned()
        } else if there {
            format!("f{}-{tail}", e.frame)
        } else {
            "- lost (overwritten in the ring, or recorded for continuous recording that had ended)".to_owned()
        }
    };
    for f in frames {
        let flips: Vec<String> = f.flips.iter().map(u64::to_string).collect();
        let _ = writeln!(
            t,
            "frame {} flips {} present {} host-present {}",
            f.frame,
            if flips.is_empty() { "-".to_owned() } else { flips.join(",") },
            f.present.map_or("-".to_owned(), |o| o.to_string()),
            f.host_present.map_or("-".to_owned(), |o| o.to_string()),
        );
        let mut execs: Vec<&RecordedExecution> = f.execs.iter().collect();
        execs.sort_by_key(|e| (e.submission, e.in_submission, e.pos));
        for e in execs {
            let _ = writeln!(
                t,
                "exec {} frame {} submission {} list-in-submission {} list {} pos {} recorded-at-frame {} program {} what {}",
                e.id, e.frame, e.submission, e.in_submission, e.list, e.pos, e.record_frame, e.program, e.what
            );
            for c in &e.copies {
                let file = match &c.outcome {
                    CopyOutcome::Copied(d) => {
                        let n = name(e, d, c.tail(e.id));
                        if n.starts_with('-') { n } else { format!("file {n}") }
                    }
                    CopyOutcome::Same(x, p) => format!("same-as exec {x} place {p}"),
                    CopyOutcome::Refused(why) => format!("refused {why}"),
                };
                let _ = writeln!(
                    t,
                    "  copy {file} role {} place {} resource {:#x} host {:#x} format {} footprint {} size {}x{}x{} box {},{},{},{} \
                     pitch {} rows {} state {:#x}",
                    c.role,
                    c.place,
                    c.resource,
                    c.host,
                    c.format,
                    c.footprint,
                    c.size[0],
                    c.size[1],
                    c.size[2],
                    c.boxed[0],
                    c.boxed[1],
                    c.boxed[2],
                    c.boxed[3],
                    c.pitch,
                    c.rows,
                    c.state,
                );
            }
            for (k, c) in e.consts.iter().enumerate() {
                let card = match &c.card {
                    Ok(d) => name(e, d, format!("e{}-c{k}-card.bin", e.id)),
                    Err(why) => format!("- {why}"),
                };
                let _ = writeln!(
                    t,
                    "  constants place {} address {:#x} bytes {} view {} bind {} submission {} card {card}",
                    c.place,
                    c.address,
                    c.size,
                    c.view,
                    if c.bind.is_empty() { "- (not readable)".to_owned() } else { format!("f{}-e{}-c{k}-bind.bin", e.frame, e.id) },
                    if c.submit.is_some() { format!("f{}-e{}-c{k}-submit.bin", e.frame, e.id) } else { "- (not readable)".to_owned() },
                );
            }
        }
        for (program, n, first, last) in &f.counted {
            let _ = writeln!(t, "counted {program} {n} submissions {first}..{last}");
        }
    }
    t
}

struct ToggleSession {
    folder: PathBuf,
    first: u64,
}

static TOGGLE_SESSION: Mutex<Option<ToggleSession>> = Mutex::new(None);
static TOGGLE_SESSION_BYTES: AtomicU64 = AtomicU64::new(0);

fn query_session_folder() -> Option<PathBuf> {
    lock_ignoring_poison(&TOGGLE_SESSION).as_ref().map(|s| s.folder.clone())
}

fn start_toggle_session(c: &Config, frame: u64) {
    let first = frame + 1;
    let folder = resolve_output_root().join(format!("record-toggle-{first}"));
    if let Err(e) = std::fs::create_dir_all(&folder) {
        tracing::warn!(error = %e, folder = %folder.display(), "pass recorder: no folder for continuous recording");
        return;
    }
    let made = access_placement(|a| {
        let want = (c.pool / c.chunk).max(2) as usize;
        while a.chunks.len() < want {
            match buffer(D3D12_HEAP_TYPE_READBACK, c.chunk, D3D12_RESOURCE_STATE_COPY_DEST) {
                Some(buffer) => a.chunks.push(ReadbackChunk { buffer, used: 0, busy: false, sealed: None, writing: false, entries: Vec::new() }),
                None => break,
            }
        }
        a.assets.clear();
        a.dropped.clear();
        a.dropped_now = false;
        a.chunks.len()
    });
    if made == 0 {
        tracing::warn!("pass recorder: no read-back buffers for continuous recording");
        return;
    }
    TOGGLE_SESSION_BYTES.store(0, Relaxed);
    let header = format_index(&[], "continuous recording", &format!("from frame {first}"), None, &[]);
    send(Job::Write(folder.join("index.txt"), None, header.into_bytes()));
    *lock_ignoring_poison(&TOGGLE_SESSION) = Some(ToggleSession { folder: folder.clone(), first });
    let _ = open_writer_channel();
    TOGGLE_MODE_ON.store(true, Relaxed);
    tracing::debug!(
        "pass recorder: continuous recording on from frame {first} into {} ({made} read-back chunks of {} MiB)",
        folder.display(),
        c.chunk >> 20
    );
}

fn stop_toggle_session(frame: u64, why: &str) {
    TOGGLE_MODE_ON.store(false, Relaxed);
    access_placement(seal_chunk);
    flush_toggle_frames(u64::MAX);
    let s = lock_ignoring_poison(&TOGGLE_SESSION).take();
    if let Some(s) = s {
        tracing::debug!(
            "pass recorder: continuous recording off at frame {frame} ({why}): frames {}..{frame} in {}, {} MiB written so \
             far (the writer finishes the rest)",
            s.first,
            s.folder.display(),
            TOGGLE_SESSION_BYTES.load(Relaxed) >> 20,
        );
    }
}

fn flush_toggle_frames(upto: u64) {
    let Some(folder) = query_session_folder() else { return };
    let closing: Vec<FrameRecord> = {
        let mut frames = lock_ignoring_poison(&FRAME_RECORDS);
        let n = frames.toggle.iter().take_while(|f| f.frame <= upto).count();
        frames.toggle.drain(..n).collect()
    };
    if closing.is_empty() {
        return;
    }
    add(at::TOGGLE_FRAMES_CLOSED, closing.len() as u64);
    let dropped = access_placement(|a| a.dropped.clone());
    let text = format_index(&closing, "", "", None, &dropped);
    send(Job::Append(folder.join("index.txt"), text));
    for f in &closing {
        write_constant_pack(&folder, f);
    }
}

struct RowSlot {
    buffer: ID3D12Resource,
    bytes: u64,
    frame: u64,
    ordinal: u64,
    pending: bool,
    width: u32,
    format: u32,
    stride: u64,
}

#[derive(Default)]
struct FlashDetector {
    slots: Vec<RowSlot>,
    last: Option<usize>,
    history: VecDeque<(u64, Vec<f32>)>,
    said: bool,
}

static FLASH_DETECTOR: Mutex<Option<FlashDetector>> = Mutex::new(None);
const ROW_SLOT_COUNT: usize = 4;

fn lookup_texel_bytes(format: u32) -> Option<u64> {
    match format {
        24 | 28 | 29 | 87 | 91 => Some(4),
        10 => Some(8),
        _ => None,
    }
}

pub(crate) fn rows(list: &ID3D12GraphicsCommandList, texture: &ID3D12Resource, frame: u64) -> bool {
    if !load_settings().is_some_and(|c| c.flash) {
        return false;
    }
    let d = unsafe { texture.GetDesc() };
    let format = d.Format.0 as u32;
    let mut guard = lock_ignoring_poison(&FLASH_DETECTOR);
    let r = guard.get_or_insert_with(FlashDetector::default);
    r.last = None;
    let Some(bpp) = lookup_texel_bytes(format) else {
        if !r.said {
            r.said = true;
            tracing::warn!(format, "pass recorder: the flash detector does not read this presented format; it is off");
        }
        return false;
    };
    let (width, height) = (d.Width as u32, d.Height);
    if height < FLASH_SAMPLE_ROWS {
        return false;
    }
    let stride = (u64::from(width) * bpp).next_multiple_of(FOOTPRINT_ALIGNMENT);
    let bytes = stride * u64::from(FLASH_SAMPLE_ROWS);
    let fitting = r.slots.iter().position(|s| !s.pending && s.bytes >= bytes);
    let at = match fitting {
        Some(at) => at,
        None => {
            let room = if r.slots.len() < ROW_SLOT_COUNT { Some(r.slots.len()) } else { r.slots.iter().position(|s| !s.pending) };
            let Some(room) = room else {
                add(at::FLASH_SLOTS_BUSY, 1);
                return false;
            };
            let Some(buffer) = buffer(D3D12_HEAP_TYPE_READBACK, bytes, D3D12_RESOURCE_STATE_COPY_DEST) else { return false };
            let slot = RowSlot { buffer, bytes, frame, ordinal: 0, pending: false, width, format, stride };
            if room == r.slots.len() {
                r.slots.push(slot);
            } else {
                r.slots[room] = slot;
            }
            room
        }
    };
    let s = &mut r.slots[at];
    (s.frame, s.ordinal, s.pending, s.width, s.format, s.stride) = (frame, 0, true, width, format, stride);
    for i in 0..FLASH_SAMPLE_ROWS {
        let y = (2 * i + 1) * height / (2 * FLASH_SAMPLE_ROWS);
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(&s.buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: stride * u64::from(i),
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: d.Format,
                        Width: width,
                        Height: 1,
                        Depth: 1,
                        RowPitch: stride as u32,
                    },
                },
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(texture) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let row = D3D12_BOX { left: 0, top: y, front: 0, right: width, bottom: y + 1, back: 1 };
        unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&row)) };
    }
    r.last = Some(at);
    add(at::FLASH_ROWS_READ, 1);
    true
}

pub(crate) fn mark_rows_submitted(recorded: bool, flown: u64) {
    if !recorded {
        return;
    }
    let mut guard = lock_ignoring_poison(&FLASH_DETECTOR);
    if let Some(r) = guard.as_mut()
        && let Some(at) = r.last.take()
    {
        r.slots[at].ordinal = if flown != 0 { flown } else { crate::host::started().max(1) };
    }
}

fn decode_half(h: u16) -> f32 {
    let (sign, exp, man) = (u32::from(h >> 15), u32::from((h >> 10) & 0x1f), u32::from(h & 0x3ff));
    let magnitude = match exp {
        0 => man as f32 / 1024.0 / 16384.0,
        31 => f32::INFINITY,
        _ => f32::from_bits(((exp + 112) << 23) | (man << 13)),
    };
    if sign == 1 { -magnitude } else { magnitude }
}

fn compute_luma(format: u32, p: &[u8]) -> f32 {
    match format {
        28 | 29 => (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.0,
        87 | 91 => (0.2126 * f32::from(p[2]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[0])) / 255.0,
        24 => {
            let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            let ch = |s: u32| ((v >> s) & 0x3ff) as f32 / 1023.0;
            0.2126 * ch(0) + 0.7152 * ch(10) + 0.0722 * ch(20)
        }
        10 => {
            let h = |i: usize| decode_half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]]));
            0.2126 * h(0) + 0.7152 * h(1) + 0.0722 * h(2)
        }
        _ => 0.0,
    }
}

fn poll_flash_detector() -> Option<(u64, u32, f32)> {
    let finished = crate::host::finished();
    let mut guard = lock_ignoring_poison(&FLASH_DETECTOR);
    let r = guard.as_mut()?;
    let mut read: Vec<(u64, Vec<f32>)> = Vec::new();
    for s in r.slots.iter_mut().filter(|s| s.pending && s.ordinal != 0 && s.ordinal <= finished) {
        s.pending = false;
        let Some(bpp) = lookup_texel_bytes(s.format) else { continue };
        let mut data = std::ptr::null_mut();
        let len = s.stride * u64::from(FLASH_SAMPLE_ROWS);
        let range = D3D12_RANGE { Begin: 0, End: len as usize };
        if unsafe { s.buffer.Map(0, Some(&range), Some(&mut data)) }.is_err() || data.is_null() {
            continue;
        }
        let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len as usize) };
        let columns = FLASH_BLOCK_COLUMNS as usize;
        let bands = (FLASH_SAMPLE_ROWS / 4) as usize;
        let mut sums = vec![0f32; bands * columns];
        let mut counts = vec![0u32; bands * columns];
        for row in 0..FLASH_SAMPLE_ROWS as usize {
            let line = &bytes[row * s.stride as usize..];
            for x in 0..s.width as usize {
                let b = (row / 4) * columns + x * columns / s.width as usize;
                sums[b] += compute_luma(s.format, &line[x * bpp as usize..][..bpp as usize]);
                counts[b] += 1;
            }
        }
        unsafe { s.buffer.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
        read.push((s.frame, sums.iter().zip(&counts).map(|(s, &n)| s / n.max(1) as f32).collect()));
    }
    read.sort_by_key(|r| r.0);
    let mut found = None;
    for (frame, means) in read {
        if r.history.back().is_some_and(|h| h.0 + 1 != frame || h.1.len() != means.len()) {
            r.history.clear();
        }
        r.history.push_back((frame, means));
        while r.history.len() > 3 {
            r.history.pop_front();
        }
        if r.history.len() < 3 {
            continue;
        }
        let (a, b, cc) = (&r.history[0].1, &r.history[1].1, &r.history[2].1);
        let mut blocks = 0;
        let mut best = 0f32;
        for i in 0..b.len() {
            let (d1, d2, d3) = ((b[i] - a[i]).abs(), (b[i] - cc[i]).abs(), (a[i] - cc[i]).abs());
            if d3 < FLASH_NEIGHBOUR_TOLERANCE {
                let score = d1.min(d2);
                best = best.max(score);
                if d1 > FLASH_LUMA_JUMP && d2 > FLASH_LUMA_JUMP {
                    blocks += 1;
                }
            }
        }
        if best > f32::from_bits(FLASH_BEST_SCORE.load(Relaxed)) {
            FLASH_BEST_SCORE.store(best.to_bits(), Relaxed);
        }
        if blocks >= FLASH_MIN_BLOCKS && found.is_none() {
            found = Some((r.history[1].0, blocks, best));
        }
    }
    found
}

pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let n = REPORT_COUNTERS.take_all();
    let f = |i: usize| n[i] as f64 / frames;
    let waiting: u64 = access_placement(|a| a.chunks.iter().filter(|ch| ch.busy && ch.sealed.is_some()).map(|ch| ch.used).sum());
    tracing::debug!(
        "  pass recorder, per frame: {:.1} watched executions, {:.1} in full, {:.1} counted only; texture copies {:.1} \
         ({:.1} MiB), refused {:.2} at the frame's cap, {:.2} for room, {:.2} while saving, {:.2} the list had no use of, {:.2} \
         multisampled or other, {:.2} dropped with their frame; {:.1} inputs copied before this frame, {:.1} asset \
         textures copied before this session; constant ranges {:.1} ({:.2} over the cap, {:.2} cut short), {:.1} read on \
         the card, {:.1} not; ring {:.1} MiB a frame of {} MiB; {:.2} executions on lists never submitted; flash detector: {:.2} \
         frames read, {:.2} with no free slot, largest score {:.3}; triggers since the start: {} flashes, {} not \
         saved, {} saves written; toggle {}: {:.2} frames closed, {} dropped, {:.1} MiB queued to the writer and {:.1} \
         written, backlog {:.1} MiB, {:.2} copies lost",
        f(at::PICKED_EXECUTIONS),
        f(at::FULL_EXECUTIONS),
        f(at::COUNTED_EXECUTIONS),
        f(at::TEXTURE_COPIES_MADE),
        f(at::TEXTURE_COPY_BYTES) / f64::from(1 << 20),
        f(at::CAP),
        f(at::REFUSED_NO_ROOM),
        f(at::REFUSED_WHILE_SAVING),
        f(at::REFUSED_NO_USE),
        f(at::REFUSED_KIND),
        f(at::REFUSED_DROPPED),
        f(at::INPUT_REUSED),
        f(at::ASSET_REUSED),
        f(at::CONSTANT_RANGES),
        f(at::CONSTANTS_OVER_BUDGET),
        f(at::CONSTANTS_TRUNCATED),
        f(at::GPU_CONSTANTS),
        f(at::GPU_CONSTANTS_MISSING),
        f(at::RING_BYTES_USED) / f64::from(1 << 20),
        load_settings().map_or(0, |c| c.ring >> 20),
        f(at::UNSUBMITTED_DROPPED),
        f(at::FLASH_ROWS_READ),
        f(at::FLASH_SLOTS_BUSY),
        f32::from_bits(FLASH_BEST_SCORE.swap(0, Relaxed)),
        SAVE_TRIGGER_TOTALS.get(0),
        SAVE_TRIGGER_TOTALS.get(1),
        SAVE_TRIGGER_TOTALS.get(2),
        if TOGGLE_MODE_ON.load(Relaxed) { "on" } else { "off" },
        f(at::TOGGLE_FRAMES_CLOSED),
        n[at::TOGGLE_FRAMES_DROPPED],
        f(at::WRITER_QUEUED_BYTES) / f64::from(1 << 20),
        f(at::WRITER_WRITTEN_BYTES) / f64::from(1 << 20),
        (WRITER_BACKLOG_BYTES.load(Relaxed) + waiting) as f64 / f64::from(1 << 20),
        f(at::POOL_COPIES_LOST),
    );
}
