// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::jpeg;
use super::run;

pub(crate) const MOST: usize = 12;
const WIDEST: u32 = 1920;
const QUALITY: u8 = 85;
const FAST: Duration = Duration::from_millis(10);
const SLOW: Duration = Duration::from_millis(200);
const BUFFERS: usize = 2;
const CHECKPOINTS: [&str; 3] = ["quarter", "half", "three_quarters"];

struct Setup {
    dir: PathBuf,
    at: [bool; 3],
}

fn setup() -> Option<&'static Setup> {
    static SETUP: OnceLock<Option<Setup>> = OnceLock::new();
    SETUP
        .get_or_init(|| {
            let dir = super::run_dir()?;
            if std::env::var("KELVAROQ_BENCH_SHOTS").is_ok_and(|v| v.trim() == "0") {
                tracing::info!("benchmark shots: none taken (KELVAROQ_BENCH_SHOTS=0)");
                return None;
            }
            let at = match std::env::var("KELVAROQ_BENCH_SHOTS_AT") {
                Ok(list) => checkpoints_of(&list),
                Err(_) => [true, false, true],
            };
            if !at.contains(&true) {
                tracing::info!("benchmark shots: none taken (KELVAROQ_BENCH_SHOTS_AT names no checkpoint)");
                return None;
            }
            Some(Setup { dir, at })
        })
        .as_ref()
}

fn checkpoints_of(list: &str) -> [bool; 3] {
    let mut at = [false; 3];
    for word in list.split(',').map(str::trim) {
        if let Some(i) = CHECKPOINTS.iter().position(|c| *c == word) {
            at[i] = true;
        }
    }
    at
}

#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    zone: usize,
    pass: usize,
    mark: usize,
    hour: i64,
    position: Option<[f64; 3]>,
    event_ns: i64,
}

impl Wanted {
    fn name(&self) -> String {
        format!("zone{}-{:02}h-q{}", self.zone, self.hour.clamp(0, 23), self.mark)
    }
}

static ARMED: AtomicBool = AtomicBool::new(false);
static WANTED: Mutex<Option<Wanted>> = Mutex::new(None);
static OUTPUT: AtomicU64 = AtomicU64::new(0);
static FORMAT: AtomicU32 = AtomicU32::new(0);

pub(crate) fn due(buffers: [u32; 2], format: DXGI_FORMAT) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| setup().is_some()) {
        return false;
    }
    OUTPUT.store((u64::from(buffers[0]) << 32) | u64::from(buffers[1]), Relaxed);
    FORMAT.store(format.0 as u32, Relaxed);
    ARMED.load(Relaxed)
}

fn layout_of(format: DXGI_FORMAT) -> Option<jpeg::Layout> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => jpeg::Layout::Rgba8,
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => jpeg::Layout::Bgra8,
        DXGI_FORMAT_R10G10B10A2_UNORM => jpeg::Layout::Rgb10a2,
        DXGI_FORMAT_R16G16B16A16_FLOAT => jpeg::Layout::Rgba16f,
        _ => return None,
    })
}

struct Readback {
    buffer: ID3D12Resource,
    bytes: u64,
    busy: bool,
}

static READBACK: Mutex<Vec<Readback>> = Mutex::new(Vec::new());

fn bytes_for(width: u32, height: u32, layout: jpeg::Layout) -> u64 {
    u64::from(pitch_for(width, layout)) * u64::from(height)
}

fn pitch_for(width: u32, layout: jpeg::Layout) -> u32 {
    (width * layout.bytes() as u32).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)
}

fn make_buffer(device: &ID3D12Device, bytes: u64) -> Option<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    let created = unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made) };
    if let Err(e) = created {
        tracing::warn!(error = %e, bytes, "benchmark shots: no read-back buffer");
        return None;
    }
    let buffer = made?;
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::ReadBack, &heap, &buffer);
    Some(buffer)
}

fn prepare(device: &ID3D12Device, bytes: u64) {
    if bytes == 0 {
        return;
    }
    let mut pool = READBACK.lock().unwrap_or_else(|e| e.into_inner());
    if pool.iter().any(|r| !r.busy && r.bytes >= bytes) {
        return;
    }
    if let Some(i) = pool.iter().position(|r| !r.busy && r.bytes < bytes) {
        pool.swap_remove(i);
    }
    if pool.len() >= BUFFERS {
        return;
    }
    let began = Instant::now();
    if let Some(buffer) = make_buffer(device, bytes) {
        tracing::info!(
            bytes,
            ms = format_args!("{:.2}", began.elapsed().as_secs_f64() * 1e3),
            "benchmark shots: a read-back buffer made ahead of the flight's pictures"
        );
        pool.push(Readback { buffer, bytes, busy: false });
    }
}

fn take_buffer(device: &ID3D12Device, bytes: u64) -> Option<(usize, ID3D12Resource)> {
    let mut pool = READBACK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = pool.iter().position(|r| !r.busy && r.bytes >= bytes) {
        pool[i].busy = true;
        return Some((i, pool[i].buffer.clone()));
    }
    if pool.len() >= BUFFERS {
        return None;
    }
    tracing::info!(bytes, "benchmark shots: no read-back buffer made ahead for this size; one made on the presenting thread");
    let buffer = make_buffer(device, bytes)?;
    pool.push(Readback { buffer: buffer.clone(), bytes, busy: true });
    Some((pool.len() - 1, buffer))
}

fn free_buffer(index: usize) {
    if let Some(r) = READBACK.lock().unwrap_or_else(|e| e.into_inner()).get_mut(index) {
        r.busy = false;
    }
}

pub(crate) struct Shot {
    bench: Option<super::drain::Ticket>,
    index: usize,
    buffer: ID3D12Resource,
    footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
    layout: jpeg::Layout,
    pq_white: Option<f32>,
    wanted: Wanted,
    copied_ns: i64,
    recorded: Duration,
}

pub(crate) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, picture: [u32; 4]) -> Option<Shot> {
    ARMED.store(false, Relaxed);
    let wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    copy(device, list, back, picture, wanted)
}

fn copy(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, picture: [u32; 4], wanted: Wanted) -> Option<Shot> {
    let began = Instant::now();
    let desc = unsafe { back.GetDesc() };
    let Some(layout) = layout_of(desc.Format) else {
        tracing::warn!(format = desc.Format.0, "benchmark shots: the output's format is not read; no picture of {}", wanted.name());
        return None;
    };
    let (bw, bh) = (desc.Width as u32, desc.Height);
    let left = picture[0].min(bw.saturating_sub(1));
    let top = picture[1].min(bh.saturating_sub(1));
    let width = picture[2].clamp(1, bw - left);
    let height = picture[3].clamp(1, bh - top);
    let Some((index, buffer)) = take_buffer(device, bytes_for(width, height, layout)) else {
        tracing::warn!("benchmark shots: no read-back buffer free; no picture of {}", wanted.name());
        return None;
    };
    let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: 0,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: desc.Format, Width: width, Height: height, Depth: 1, RowPitch: pitch_for(width, layout) },
    };
    unsafe {
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(back),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let area = D3D12_BOX { left, top, front: 0, right: left + width, bottom: top + height, back: 1 };
        list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&area));
    }
    let pq_white = crate::diag::capture::pq_white(desc.Format);
    Some(Shot {
        bench: super::drain::capture(),
        index,
        buffer,
        footprint,
        layout,
        pq_white,
        wanted,
        copied_ns: super::now_ns(),
        recorded: began.elapsed(),
    })
}

pub(crate) fn sent(host: &crate::host::Host, shot: Shot) {
    match writer() {
        Some(w) => w.send(host, shot),
        None => free_buffer(shot.index),
    }
}

pub(crate) fn not_sent(shot: Shot) {
    free_buffer(shot.index);
    if let Some(ticket) = shot.bench {
        ticket.confirm();
    }
    let mut wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    if wanted.is_none() {
        *wanted = Some(shot.wanted);
        ARMED.store(true, Relaxed);
    }
}

struct Writer {
    fence: ID3D12Fence,
    signalled: AtomicU64,
    send: Mutex<Sender<(Shot, u64, Duration)>>,
}

impl Writer {
    fn start(device: &ID3D12Device, folder: PathBuf) -> Option<Writer> {
        let fence: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        let (send, receive) = std::sync::mpsc::channel();
        let waited = fence.clone();
        std::thread::Builder::new().name("kelvaroq-bench-shots".into()).spawn(move || write(&receive, &waited, &folder)).ok()?;
        Some(Writer { fence, signalled: AtomicU64::new(0), send: Mutex::new(send) })
    }

    fn send(&self, host: &crate::host::Host, shot: Shot) {
        let began = Instant::now();
        let value = self.signalled.fetch_add(1, Relaxed) + 1;
        if let Err(e) = host.signal_own(&self.fence, value) {
            tracing::warn!(error = %e, "benchmark shots: our fence not signalled; no picture of {}", shot.wanted.name());
            free_buffer(shot.index);
            return;
        }
        let signal = began.elapsed();
        let _ = self.send.lock().unwrap_or_else(|e| e.into_inner()).send((shot, value, signal));
    }
}

fn writer() -> Option<&'static Writer> {
    static WRITER: OnceLock<Option<Writer>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let setup = setup()?;
            let host = crate::host::host()?;
            let w = Writer::start(&host.device, setup.dir.join("shots"));
            if w.is_none() {
                tracing::warn!("benchmark shots: no writer thread; no picture written");
            }
            w
        })
        .as_ref()
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cost {
    pub(crate) recorded: Duration,
    pub(crate) signal: Duration,
    pub(crate) card: Duration,
    pub(crate) rgb: Duration,
    pub(crate) scale: Duration,
    pub(crate) encode: Duration,
    pub(crate) files: Duration,
    pub(crate) bytes: usize,
}

static LAST_COST: Mutex<Option<Cost>> = Mutex::new(None);

struct Entry {
    file: String,
    wanted: Wanted,
    size: [u32; 2],
    source: [u32; 2],
    bytes: usize,
    late_ms: f64,
}

fn write(receive: &Receiver<(Shot, u64, Duration)>, fence: &ID3D12Fence, folder: &Path) {
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
    let mut entries: Vec<Entry> = Vec::new();
    for (shot, value, signal) in receive {
        let waited = Instant::now();
        let until = waited + Duration::from_secs(10);
        while unsafe { fence.GetCompletedValue() } < value && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        let completed = unsafe { fence.GetCompletedValue() };
        if completed < value {
            tracing::warn!("benchmark shots: the copy not run after 10 s; no picture of {}", shot.wanted.name());
            continue;
        }
        let mut cost = Cost { recorded: shot.recorded, signal, card: waited.elapsed(), ..Cost::default() };
        let f = shot.footprint.Footprint;
        let at = Instant::now();
        let mut data = std::ptr::null_mut();
        let picture = unsafe {
            if shot.buffer.Map(0, None, Some(&mut data)).is_ok() {
                let rows = std::slice::from_raw_parts(data.cast::<u8>(), f.RowPitch as usize * f.Height as usize);
                let picture = rgb(shot.layout, shot.pq_white, f.Width, f.Height, f.RowPitch as usize, rows);
                shot.buffer.Unmap(0, None);
                picture
            } else {
                None
            }
        };
        free_buffer(shot.index);
        if let Some(ticket) = shot.bench {
            ticket.copied(completed, value);
        }
        cost.rgb = at.elapsed();
        let Some(picture) = picture else {
            tracing::warn!("benchmark shots: the read-back not read; no picture of {}", shot.wanted.name());
            continue;
        };
        let at = Instant::now();
        let small = jpeg::scaled(&picture, WIDEST);
        cost.scale = at.elapsed();
        let at = Instant::now();
        let bytes = jpeg::encode(&small, QUALITY);
        cost.encode = at.elapsed();
        let at = Instant::now();
        let file = format!("{}.jpg", shot.wanted.name());
        let late_ms = (shot.copied_ns - shot.wanted.event_ns) as f64 / 1e6;
        let entry = Entry { file, size: [small.width, small.height], source: [f.Width, f.Height], bytes: bytes.len(), late_ms, wanted: shot.wanted };
        if let Err(e) = put(folder, &entry.file, &bytes) {
            tracing::warn!(error = %e, "benchmark shots: {} not written", entry.file);
            continue;
        }
        entries.retain(|e| e.file != entry.file);
        entries.push(entry);
        if let Err(e) = put(folder, "shots.json", listing(&entries).as_bytes()) {
            tracing::warn!(error = %e, "benchmark shots: shots.json not written");
        }
        cost.files = at.elapsed();
        cost.bytes = bytes.len();
        *LAST_COST.lock().unwrap_or_else(|e| e.into_inner()) = Some(cost);
        let e = entries.last().map_or_else(String::new, |e| {
            format!(
                "zone {} at {} h ({}, pass {}): shots/{}, {}x{} from {}x{}, {} KB, {:.1} ms after the checkpoint",
                e.wanted.zone,
                e.wanted.hour,
                CHECKPOINTS[e.wanted.mark - 1],
                e.wanted.pass,
                e.file,
                e.size[0],
                e.size[1],
                e.source[0],
                e.source[1],
                e.bytes / 1024,
                e.late_ms
            )
        });
        let us = |d: Duration| d.as_secs_f64() * 1e6;
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        tracing::info!(
            "benchmark shots: {e}; on the presenting thread {:.0} us (copy recorded) and {:.0} us (fence), then on ours the \
             card's copy waited {:.1} ms, RGB {:.1} ms, scaled {:.1} ms, encoded {:.1} ms, files {:.1} ms",
            us(cost.recorded),
            us(cost.signal),
            ms(cost.card),
            ms(cost.rgb),
            ms(cost.scale),
            ms(cost.encode),
            ms(cost.files)
        );
    }
}

fn rgb(layout: jpeg::Layout, pq_white: Option<f32>, width: u32, height: u32, pitch: usize, rows: &[u8]) -> Option<jpeg::Rgb> {
    match (layout, pq_white) {
        (jpeg::Layout::Rgb10a2, Some(white)) => {
            let rgba = crate::diag::capture::pq_rows_to_rgba8(width, height, pitch, rows, white)?;
            jpeg::rgb(jpeg::Layout::Rgba8, width, height, 4 * width as usize, &rgba)
        }
        _ => jpeg::rgb(layout, width, height, pitch, rows),
    }
}

fn put(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let part = folder.join(format!("{name}.part"));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, folder.join(name))
}

fn listing(entries: &[Entry]) -> String {
    let shots: Vec<String> = entries
        .iter()
        .map(|e| {
            let position = e.wanted.position.map_or_else(|| "null".to_owned(), |[x, y, z]| format!("[{x:.2},{y:.2},{z:.2}]"));
            format!(
                "{{\"file\":\"{}\",\"zone\":{},\"pass\":{},\"checkpoint\":\"{}\",\"hour\":{},\"position\":{position},\
                 \"width\":{},\"height\":{},\"source\":[{},{}],\"bytes\":{},\"late_ms\":{:.1}}}",
                e.file,
                e.wanted.zone,
                e.wanted.pass,
                CHECKPOINTS[e.wanted.mark - 1],
                e.wanted.hour,
                e.size[0],
                e.size[1],
                e.source[0],
                e.source[1],
                e.bytes,
                e.late_ms
            )
        })
        .collect();
    format!("{{\"format\":\"kelvaroq-bench-shots\",\"version\":1,\"shots\":[{}]}}\n", shots.join(","))
}

static STARTED: OnceLock<()> = OnceLock::new();

pub(super) fn start() {
    STARTED.get_or_init(|| {
        let Some(setup) = setup() else { return };
        let at: Vec<&str> = CHECKPOINTS.iter().zip(setup.at).filter(|(_, on)| *on).map(|(c, _)| *c).collect();
        tracing::info!(
            checkpoints = %at.join(","),
            most = MOST,
            widest = WIDEST,
            quality = QUALITY,
            "benchmark shots: a picture of the output at the same places of each zone's flight, into shots/ of the run folder"
        );
        if let Err(e) = std::thread::Builder::new().name("kelvaroq-bench-shots-events".into()).spawn(move || watch(setup)) {
            tracing::warn!(error = %e, "benchmark shots: no thread, no pictures");
        }
    });
}

struct Tail {
    path: PathBuf,
    file: Option<File>,
    offset: u64,
    partial: String,
    retry: Option<Instant>,
}

impl Tail {
    fn lines(&mut self) -> Vec<String> {
        if self.file.is_none() {
            if self.retry.is_some_and(|at| at.elapsed() < Duration::from_millis(250)) {
                return Vec::new();
            }
            match File::open(&self.path) {
                Ok(f) => self.file = Some(f),
                Err(_) => {
                    self.retry = Some(Instant::now());
                    return Vec::new();
                }
            }
        }
        let Some(file) = self.file.as_mut() else { return Vec::new() };
        let Ok(len) = file.metadata().map(|m| m.len()) else { return Vec::new() };
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset || file.seek(SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }
        self.offset += bytes.len() as u64;
        self.partial.push_str(&String::from_utf8_lossy(&bytes));
        let Some(end) = self.partial.rfind('\n') else { return Vec::new() };
        let lines = self.partial[..end].lines().map(str::to_owned).collect();
        self.partial.drain(..=end);
        lines
    }
}

fn position_of(line: &str) -> Option<[f64; 3]> {
    let at = line.find("\"position\"")? + "\"position\"".len();
    let rest = line[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('[')?;
    let inner = &rest[..rest.find(']')?];
    let mut values = inner.split(',').map(|v| v.trim().parse::<f64>().ok());
    let p = [values.next()??, values.next()??, values.next()??];
    p.iter().all(|v| v.is_finite()).then_some(p)
}

struct Follow {
    passes: Vec<run::Pass>,
    at: [bool; 3],
    pass: usize,
    zone: usize,
    warmup: bool,
    flying: bool,
    taken: HashSet<(usize, usize)>,
}

#[derive(Debug, PartialEq)]
enum Step {
    Nothing,
    Flight,
    Take(Wanted),
    End,
}

impl Follow {
    fn new(passes: Vec<run::Pass>, at: [bool; 3]) -> Follow {
        Follow { passes, at, pass: 0, zone: 0, warmup: false, flying: false, taken: HashSet::new() }
    }

    fn complete(&self) -> bool {
        let zones: HashSet<usize> = self.passes.iter().filter(|p| !p.warmup).map(|p| p.zone).collect();
        let at = self.at.iter().filter(|on| **on).count();
        !zones.is_empty() && self.taken.len() >= (zones.len() * at).min(MOST)
    }

    fn step(&mut self, line: &str) -> Step {
        let Some(e) = run::event(line) else { return Step::Nothing };
        match (e.kind.as_str(), e.name.as_str()) {
            ("pass", n) => {
                if let Ok(n) = n.parse::<usize>() {
                    let planned = self.passes.get(n.wrapping_sub(1)).copied();
                    self.pass = n;
                    self.zone = planned.map_or(n, |p| p.zone);
                    self.warmup = planned.is_some_and(|p| p.warmup);
                }
                Step::Nothing
            }
            ("phase", "flight") => {
                self.flying = true;
                if self.warmup { Step::Nothing } else { Step::Flight }
            }
            ("checkpoint", name) => {
                let Some(i) = CHECKPOINTS.iter().position(|c| *c == name) else { return Step::Nothing };
                if !self.at[i] || self.warmup || self.zone == 0 || self.taken.len() >= MOST || !self.taken.insert((self.zone, i + 1)) {
                    return Step::Nothing;
                }
                Step::Take(Wanted {
                    zone: self.zone,
                    pass: self.pass,
                    mark: i + 1,
                    hour: run::int_field(line, "hour").unwrap_or(-1),
                    position: position_of(line),
                    event_ns: e.ns,
                })
            }
            ("finish", "flyover") => {
                self.flying = false;
                Step::Nothing
            }
            ("finish", "session") | ("error", _) => Step::End,
            _ => Step::Nothing,
        }
    }
}

fn watch(setup: &'static Setup) {
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
    let mut follow = Follow::new(super::plan(&setup.dir).0, setup.at);
    let mut tail = Tail { path: setup.dir.join("scenario.jsonl"), file: None, offset: 0, partial: String::new(), retry: None };
    let mut taken_all: Option<Instant> = None;
    let mut let_go = false;
    loop {
        std::thread::sleep(if follow.flying && taken_all.is_none() { FAST } else { SLOW });
        if !let_go && taken_all.is_some_and(|at| at.elapsed() >= Duration::from_secs(5)) && !ARMED.load(Relaxed) {
            let mut pool = READBACK.lock().unwrap_or_else(|e| e.into_inner());
            if pool.iter().all(|r| !r.busy) {
                pool.clear();
                let_go = true;
                tracing::info!(taken = follow.taken.len(), "benchmark shots: every picture of the run taken; the read-back buffers let go");
            }
        }
        for line in tail.lines() {
            match follow.step(&line) {
                Step::Nothing => {}
                Step::Flight if taken_all.is_some() => {}
                Step::Flight => {
                    let output = OUTPUT.load(Relaxed);
                    let layout = layout_of(DXGI_FORMAT(FORMAT.load(Relaxed) as i32));
                    if let (Some(host), Some(layout)) = (crate::host::host(), layout) {
                        prepare(&host.device, bytes_for((output >> 32) as u32, output as u32, layout));
                    }
                    let _ = writer();
                }
                Step::Take(wanted) => {
                    let mut slot = WANTED.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(old) = slot.replace(wanted) {
                        tracing::info!("benchmark shots: no present took the picture of {} before the next checkpoint", old.name());
                    }
                    ARMED.store(true, Relaxed);
                    if follow.complete() {
                        taken_all = Some(Instant::now());
                    }
                }
                Step::End => {
                    std::thread::sleep(Duration::from_secs(3));
                    ARMED.store(false, Relaxed);
                    let mut pool = READBACK.lock().unwrap_or_else(|e| e.into_inner());
                    if pool.iter().all(|r| !r.busy) {
                        pool.clear();
                    }
                    tracing::info!(taken = follow.taken.len(), "benchmark shots: the session is over");
                    return;
                }
            }
        }
    }
}
