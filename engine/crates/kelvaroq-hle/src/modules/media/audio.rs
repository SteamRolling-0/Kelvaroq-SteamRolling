// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard};
use std::time::Instant;

use super::{decode_lead, realtime, realtime_host};
use crate::modules::system::xasync::E_INVALIDARG;
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

#[cfg(feature = "diagnostics")]
pub fn timing_probe() {
    if !tracing::enabled!(tracing::Level::TRACE) {
        return;
    }
    let _ = std::thread::Builder::new().name("kelvaroq timing probe".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let at = Instant::now();
            unsafe { windows_sys::Win32::System::Threading::Sleep(1) };
            let ms = at.elapsed().as_secs_f32() * 1000.0;
            tracing::trace!(ms, "Sleep(1): took");
        }
    });
}

const E_FAIL: HRESULT = 0x8000_4005_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Block {
    size: usize,
    apu: u32,
    layout: Layout,
}

struct Heap {
    blocks: BTreeMap<usize, Block>,
    by_apu: BTreeMap<u32, usize>,
    free: BTreeMap<u32, u32>,
    created: bool,
}

static HEAP: Mutex<Heap> = Mutex::new(Heap {
    blocks: BTreeMap::new(),
    by_apu: BTreeMap::new(),
    free: BTreeMap::new(),
    created: false,
});

const FIRST_DEVICE_ADDRESS: u32 = 0x0001_0000;

impl Heap {
    fn take(&mut self, size: u32, align: u32) -> Option<u32> {
        if self.free.is_empty() && !self.created {
            self.free.insert(FIRST_DEVICE_ADDRESS, u32::MAX);
        }
        self.created = true;
        let (start, end, apu) = self.free.iter().find_map(|(&start, &end)| {
            let apu = start.checked_next_multiple_of(align)?;
            (apu.checked_add(size)? <= end).then_some((start, end, apu))
        })?;
        self.free.remove(&start);
        if start < apu {
            self.free.insert(start, apu);
        }
        if apu + size < end {
            self.free.insert(apu + size, end);
        }
        Some(apu)
    }

    fn give_back(&mut self, mut start: u32, mut end: u32) {
        if let Some((&before, &before_end)) = self.free.range(..start).next_back()
            && before_end == start
        {
            self.free.remove(&before);
            start = before;
        }
        if let Some(after_end) = self.free.remove(&end) {
            end = after_end;
        }
        self.free.insert(start, end);
    }
}

fn allocate_device_block(size: usize, align: usize) -> Option<(*mut u8, u32)> {
    allocate_device_block_with(size, align, kelvaroq_gpu::heap::system_alloc_zeroed)
}

fn allocate_device_block_with(
    size: usize,
    align: usize,
    zeroed: impl FnOnce(Layout) -> *mut u8,
) -> Option<(*mut u8, u32)> {
    let layout = Layout::from_size_align(size.max(1), align.max(16)).ok()?;
    let device_size = u32::try_from(layout.size()).ok()?;
    let ptr = zeroed(layout);
    if ptr.is_null() {
        return None;
    }
    let apu = {
        let mut heap = lock(&HEAP);
        let apu = heap.take(device_size, align as u32);
        if let Some(apu) = apu {
            heap.blocks.insert(ptr as usize, Block { size, apu, layout });
            heap.by_apu.insert(apu, ptr as usize);
        }
        apu
    };
    let Some(apu) = apu else {
        unsafe { std::alloc::dealloc(ptr, layout) };
        return None;
    };
    if size >= 32 << 20 {
        tracing::debug!(mb = size >> 20, at = ?ptr, "audio memory: given to the title from our allocator");
    }
    super::resident::track(ptr, layout.size(), super::resident::Kind::Heap);
    Some((ptr, apu))
}

fn release_device_block(ptr: *mut u8) {
    let mut heap = lock(&HEAP);
    let Some(block) = heap.blocks.remove(&(ptr as usize)) else {
        return;
    };
    heap.by_apu.remove(&block.apu);
    heap.give_back(block.apu, block.apu + block.layout.size() as u32);
    drop(heap);
    super::resident::untrack(ptr);
    unsafe { std::alloc::dealloc(ptr, block.layout) };
}

pub extern "system" fn ApuCreateHeap(cached: u32, _non_cached: u32) -> HRESULT {
    const ALREADY_ALLOCATED: HRESULT = 0x8ACA_0001_u32 as i32;
    if cached == 0 {
        return E_INVALIDARG;
    }
    let mut heap = lock(&HEAP);
    if heap.created {
        return ALREADY_ALLOCATED;
    }
    heap.created = true;
    heap.free.insert(FIRST_DEVICE_ADDRESS, u32::MAX);
    S_OK
}

pub extern "system" fn ApuMapApuAddress(apu: u32) -> *mut c_void {
    host_address_of(apu).map_or(std::ptr::null_mut(), |p| p.cast())
}

fn device_address_of(ptr: usize) -> u32 {
    let heap = lock(&HEAP);
    match heap.blocks.range(..=ptr).next_back() {
        Some((&start, block)) if ptr < start + block.size.max(1) => {
            block.apu + (ptr - start) as u32
        }
        _ => 0,
    }
}

fn host_address_of(apu: u32) -> Option<*mut u8> {
    let heap = lock(&HEAP);
    let (&start, &host) = heap.by_apu.range(..=apu).next_back()?;
    let block = &heap.blocks[&host];
    (apu < start.saturating_add(block.size.max(1) as u32))
        .then(|| (host + (apu - start) as usize) as *mut u8)
}

fn heap_bytes<'a>(apu: u32, len: usize) -> Option<&'a mut [u8]> {
    let heap = lock(&HEAP);
    let (&start, &host) = heap.by_apu.range(..=apu).next_back()?;
    let offset = (apu - start) as usize;
    (offset + len <= heap.blocks[&host].size)
        .then(|| unsafe { std::slice::from_raw_parts_mut((host + offset) as *mut u8, len) })
}

pub extern "system" fn ApuAlloc(
    out: *mut *mut c_void,
    apu: *mut u32,
    size: u32,
    align: u32,
    _flags: u32,
) -> HRESULT {
    if out.is_null() || size == 0 || align < 4 || !align.is_power_of_two() {
        return E_INVALIDARG;
    }
    let Some((ptr, address)) = allocate_device_block(size as usize, align as usize) else {
        return E_OUTOFMEMORY;
    };
    unsafe {
        out.write(ptr.cast());
        if !apu.is_null() {
            apu.write(address);
        }
    }
    S_OK
}

pub extern "system" fn ApuFree(ptr: *mut c_void) {
    release_device_block(ptr.cast());
}

pub extern "system" fn ApuMapVirtualAddress(ptr: *const c_void) -> u32 {
    device_address_of(ptr as usize)
}

pub extern "system" fn ApuIsVirtualAddressValid(ptr: *const c_void, align: u32) -> bool {
    let apu = device_address_of(ptr as usize);
    apu != 0 && (align == 0 || apu.is_multiple_of(align))
}

#[repr(C, packed)]
pub struct ShapeContexts {
    counts: [u32; 6],
    arrays: [*mut c_void; 6],
    apu: [u32; 6],
}

const SHAPE_CONTEXT_SIZES: [usize; 6] = [32, 256, 256, 16, 64, 256];

static SHAPE_ARRAYS: Mutex<Option<[usize; 6]>> = Mutex::new(None);

pub extern "system" fn AcpHalAllocateShapeContexts(contexts: *mut ShapeContexts) -> HRESULT {
    if contexts.is_null() {
        return E_INVALIDARG;
    }
    let mut allocated = lock(&SHAPE_ARRAYS);
    if allocated.is_some() {
        return E_FAIL;
    }
    let counts = unsafe { std::ptr::addr_of!((*contexts).counts).read_unaligned() };
    let mut arrays: [*mut c_void; 6] = [std::ptr::null_mut(); 6];
    let mut addresses = [0u32; 6];
    for i in 0..6 {
        if counts[i] == 0 {
            continue;
        }
        let Some((ptr, apu)) = allocate_device_block(counts[i] as usize * SHAPE_CONTEXT_SIZES[i], 256) else {
            arrays.iter().for_each(|&p| release_device_block(p.cast()));
            return E_OUTOFMEMORY;
        };
        (arrays[i], addresses[i]) = (ptr.cast(), apu);
    }
    unsafe {
        std::ptr::addr_of_mut!((*contexts).arrays).write_unaligned(arrays);
        std::ptr::addr_of_mut!((*contexts).apu).write_unaligned(addresses);
    }
    *allocated = Some(arrays.map(|p| p as usize));
    let mut xma = XMA.write().unwrap_or_else(|e| e.into_inner());
    xma.array = arrays[4] as usize;
    xma.voices = (0..counts[4]).map(|_| Slot::new()).collect();
    S_OK
}

pub extern "system" fn AcpHalReleaseShapeContexts() -> HRESULT {
    match lock(&SHAPE_ARRAYS).take() {
        Some(arrays) => {
            *XMA.write().unwrap_or_else(|e| e.into_inner()) = Xma::EMPTY;
            lock(&CARRIES).clear();
            arrays.iter().for_each(|&p| release_device_block(p as *mut u8));
            S_OK
        }
        None => E_FAIL,
    }
}

use kelvaroq_formats::xma;

const ENABLE_XMA: u32 = 5;
const ENABLE_XMAS: u32 = 6;
const DISABLE_XMA: u32 = 7;
const DISABLE_XMAS: u32 = 8;
const ADVANCE_XMA_READ: u32 = 18;

const XMA_BLOCK_SIZE: usize = 256;
const PCM_SAMPLES_PER_BLOCK: usize = XMA_BLOCK_SIZE / 2;
const STATUS_INPUTS_EXHAUSTED: u32 = 4;

fn v2() -> bool {
    static V2: OnceLock<bool> = OnceLock::new();
    *V2.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_XMA_V2").is_none_or(|v| v != "0");
        tracing::info!(on, "XMA decoder: second version (KELVAROQ_XMA_V2)");
        on
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Latency {
    #[default]
    Auto,
    Low,
    Safe,
}

impl Latency {
    pub fn of_word(word: &str) -> Option<Latency> {
        Some(match word.trim().to_ascii_lowercase().as_str() {
            "auto" => Latency::Auto,
            "low" => Latency::Low,
            "safe" => Latency::Safe,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            Latency::Auto => "auto",
            Latency::Low => "low",
            Latency::Safe => "safe",
        }
    }
}

static LATENCY: AtomicU32 = AtomicU32::new(0);

pub fn set_latency(latency: Latency) {
    LATENCY.store(latency as u32, Ordering::Relaxed);
}

pub fn latency() -> Latency {
    match LATENCY.load(Ordering::Relaxed) {
        1 => Latency::Low,
        2 => Latency::Safe,
        _ => Latency::Auto,
    }
}

pub fn v2_on() -> bool {
    v2()
}

pub fn lead_ms() -> u32 {
    static LEAD: OnceLock<u32> = OnceLock::new();
    *LEAD.get_or_init(|| {
        let set = std::env::var("KELVAROQ_AUDIO_LEAD_MS").ok();
        let lead_ms = decode_lead::lead_ms_of(set.as_deref());
        tracing::info!(
            lead_ms,
            "XMA decoder: each playing voice keeps this much decoded past its full ring, and the \
             title's consume refills the ring from it (KELVAROQ_AUDIO_LEAD_MS, 0 off; default \
             decoder only)"
        );
        lead_ms
    })
}

#[derive(Debug, Clone, Copy)]
struct Ahead {
    latency: Latency,
    rate_frames: usize,
    lead_ms: u32,
}

impl Ahead {
    fn current() -> Ahead {
        Ahead { latency: latency(), rate_frames: frames_ahead_for_frame_rate(), lead_ms: lead_ms() }
    }

    fn frames(self, dry: u32, rate: u32) -> usize {
        const MOST: usize = 4;
        let lead = decode_lead::frames(self.lead_ms, rate, xma::SAMPLES_PER_FRAME);
        match self.latency {
            Latency::Low => 0,
            Latency::Safe if lead > 0 => self.rate_frames.max(lead + MOST),
            Latency::Safe => MOST.max(self.rate_frames),
            Latency::Auto => (dry as usize).min(MOST).max(self.rate_frames).max(lead),
        }
    }

    fn samples(self, slot: &Slot, context: Context) -> usize {
        let frames = self.frames(slot.dry.load(Ordering::Relaxed), rate(context));
        frames * xma::SAMPLES_PER_FRAME * context.channels()
    }

    fn rings_first(self) -> bool {
        self.lead_ms > 0 && v2()
    }
}

struct FrameClock {
    samples: VecDeque<(Instant, u64)>,
    looked: Option<Instant>,
    frame_us: u64,
}

const FRAME_LOOK: std::time::Duration = std::time::Duration::from_millis(250);
const FRAME_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);
const FRAME_US_FREE: u64 = 33_400;
const FRAME_AHEAD_MOST: usize = 12;

static FRAME_CLOCK: Mutex<FrameClock> = Mutex::new(FrameClock { samples: VecDeque::new(), looked: None, frame_us: 0 });

fn frames_ahead_for_frame_rate() -> usize {
    let mut c = lock(&FRAME_CLOCK);
    let now = Instant::now();
    if c.looked.is_none_or(|at| now.duration_since(at) >= FRAME_LOOK) {
        c.looked = Some(now);
        c.samples.push_back((now, kelvaroq_gpu::submission::frame::current()));
        while c.samples.front().is_some_and(|&(at, _)| now.duration_since(at) > FRAME_WINDOW) {
            c.samples.pop_front();
        }
        c.frame_us = match (c.samples.front(), c.samples.back()) {
            (Some(&(t0, f0)), Some(&(t1, f1))) if f1 > f0 => t1.duration_since(t0).as_micros() as u64 / (f1 - f0),
            _ => 0,
        };
    }
    frames_for(c.frame_us)
}

fn frames_for(frame_us: u64) -> usize {
    if frame_us <= FRAME_US_FREE {
        return 0;
    }
    let per_frame_us = xma::SAMPLES_PER_FRAME as u64 * 1_000_000 / 48_000;
    ((2 * frame_us).div_ceil(per_frame_us) as usize).min(FRAME_AHEAD_MOST)
}

const CARRY_TAG: [u8; 4] = *b"KXO1";
const CARRY_HEADER: usize = 10;

fn carry_bytes(channels: usize) -> usize {
    CARRY_HEADER + xma::SAMPLES_PER_FRAME / 2 * channels * 2
}

fn write_record(out: &mut [u8], channels: usize, carry: &xma::Carry) {
    out[..4].copy_from_slice(&CARRY_TAG);
    out[4] = channels as u8;
    out[5] = 0;
    out[6..8].copy_from_slice(&carry.block_len[0].to_le_bytes());
    out[8..10].copy_from_slice(&carry.block_len[1].to_le_bytes());
    for (pair, s) in out[CARRY_HEADER..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(&carry.samples)
    {
        pair.copy_from_slice(&s.to_le_bytes());
    }
}

fn read_record(bytes: &mut [u8], channels: usize) -> Option<xma::Carry> {
    if bytes[..4] != CARRY_TAG || usize::from(bytes[4]) != channels {
        return None;
    }
    let carry = xma::Carry {
        block_len: [
            u16::from_le_bytes([bytes[6], bytes[7]]),
            u16::from_le_bytes([bytes[8], bytes[9]]),
        ],
        samples: bytes[CARRY_HEADER..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect(),
    };
    bytes[..4].fill(0);
    Some(carry)
}

fn carry_mark_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_XMA_CARRY_MARK").is_none_or(|v| v.to_str().map(str::trim) != Some("0"));
        tracing::info!(
            on,
            "XMA joins: the decoder state stays with us, the title's overlap buffer gets a 16-byte mark \
             (KELVAROQ_XMA_CARRY_MARK=0: the state written whole into the buffer, as before)"
        );
        on
    })
}

const MARK_TAG: [u8; 4] = *b"KXM1";
const MARK_BYTES: usize = 16;
const CARRIES_MOST: usize = 1024;

struct Carries {
    last: u64,
    kept: BTreeMap<u64, (usize, xma::Carry)>,
}

impl Carries {
    const EMPTY: Carries = Carries { last: 0, kept: BTreeMap::new() };

    fn keep(&mut self, old: Option<u64>, channels: usize, carry: xma::Carry) -> u64 {
        if let Some(old) = old {
            self.kept.remove(&old);
        }
        self.last += 1;
        self.kept.insert(self.last, (channels, carry));
        while self.kept.len() > CARRIES_MOST {
            self.kept.pop_first();
        }
        self.last
    }

    fn take(&mut self, key: u64) -> Option<(usize, xma::Carry)> {
        self.kept.remove(&key)
    }

    fn clear(&mut self) {
        self.kept.clear();
    }
}

static CARRIES: Mutex<Carries> = Mutex::new(Carries::EMPTY);

fn read_mark(bytes: &[u8]) -> Option<(usize, u64)> {
    let mark = bytes.get(..MARK_BYTES)?;
    (mark[..4] == MARK_TAG).then(|| (usize::from(mark[4]), u64::from_le_bytes(mark[8..16].try_into().unwrap_or_default())))
}

fn write_mark(out: &mut [u8], channels: usize, carry: xma::Carry, carries: &mut Carries) -> bool {
    let Some(out) = out.get_mut(..MARK_BYTES) else {
        return false;
    };
    let key = carries.keep(read_mark(out).map(|(_, key)| key), channels, carry);
    out[..4].copy_from_slice(&MARK_TAG);
    out[4] = channels as u8;
    out[5..8].fill(0);
    out[8..16].copy_from_slice(&key.to_le_bytes());
    true
}

fn take_mark(bytes: &mut [u8], channels: usize, carries: &mut Carries) -> Option<xma::Carry> {
    let (marked, key) = read_mark(bytes).filter(|&(marked, _)| marked == channels)?;
    bytes[..MARK_BYTES].fill(0);
    carries.take(key).filter(|(kept, _)| *kept == marked).map(|(_, carry)| carry)
}

static JOINS_RESUMED: AtomicU64 = AtomicU64::new(0);
static JOINS_COLD: AtomicU64 = AtomicU64::new(0);

fn save_carry(context: Context, decoder: &xma::FrameDecoder) -> bool {
    let address = context.get(8);
    let channels = decoder.channel_count();
    if address == 0 {
        return false;
    }
    let saved = if carry_mark_on() {
        heap_bytes(address, MARK_BYTES)
            .is_some_and(|out| write_mark(out, channels, decoder.export_carry(), &mut lock(&CARRIES)))
    } else {
        heap_bytes(address, carry_bytes(channels))
            .map(|out| write_record(out, channels, &decoder.export_carry()))
            .is_some()
    };
    if !saved {
        JOINS_COLD.fetch_add(1, Ordering::Relaxed);
    }
    saved
}

fn resume_carry(context: Context, channels: usize, rate: u32) -> Option<xma::FrameDecoder> {
    let address = context.get(8);
    if address == 0 {
        return None;
    }
    let carry = if carry_mark_on() {
        let bytes = heap_bytes(address, MARK_BYTES)?;
        let named = read_mark(bytes).is_some_and(|(marked, _)| marked == channels);
        let carry = take_mark(bytes, channels, &mut lock(&CARRIES));
        if named && carry.is_none() {
            JOINS_COLD.fetch_add(1, Ordering::Relaxed);
        }
        carry?
    } else {
        read_record(heap_bytes(address, carry_bytes(channels))?, channels)?
    };
    let mut decoder = xma::FrameDecoder::new(channels, rate);
    let resumed = decoder.resume(&carry);
    JOINS_RESUMED.fetch_add(u64::from(resumed), Ordering::Relaxed);
    JOINS_COLD.fetch_add(u64::from(!resumed), Ordering::Relaxed);
    resumed.then_some(decoder)
}

fn rate(context: Context) -> u32 {
    const SAMPLE_RATES: [u32; 4] = [24_000, 32_000, 44_100, 48_000];
    SAMPLE_RATES[context.field(1, 27, 2) as usize]
}

struct XmaVoice {
    decoder: Option<xma::FrameDecoder>,
    pcm: VecDeque<i16>,
    skip: usize,
    ended: bool,
    trace: Trace,
}

struct Trace {
    since: Instant,
    produced: usize,
    frames: u32,
    bad_frames: u32,
    peak: i16,
    ended_ms: Option<u128>,
    stall_said: bool,
}

struct Slot {
    voice: Mutex<Option<XmaVoice>>,
    pending: AtomicU32,
    taken: AtomicU64,
    takes: AtomicU32,
    partial_takes: AtomicU32,
    drained: AtomicBool,
    dry: AtomicU32,
    emptied_at: AtomicU64,
}

impl Slot {
    fn new() -> Slot {
        Slot {
            voice: Mutex::new(None),
            pending: AtomicU32::new(0),
            taken: AtomicU64::new(0),
            takes: AtomicU32::new(0),
            partial_takes: AtomicU32::new(0),
            drained: AtomicBool::new(false),
            dry: AtomicU32::new(0),
            emptied_at: AtomicU64::new(0),
        }
    }

    fn try_voice(&self) -> Option<MutexGuard<'_, Option<XmaVoice>>> {
        match self.voice.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
}

struct Xma {
    array: usize,
    voices: Vec<Slot>,
}

impl Xma {
    const EMPTY: Xma = Xma {
        array: 0,
        voices: Vec::new(),
    };
}

static XMA: RwLock<Xma> = RwLock::new(Xma::EMPTY);

fn xma() -> RwLockReadGuard<'static, Xma> {
    XMA.read().unwrap_or_else(|e| e.into_inner())
}

static ACTIVE: AtomicU32 = AtomicU32::new(0);
static PASSES: AtomicU64 = AtomicU64::new(0);
static PASS_NANOS: AtomicU64 = AtomicU64::new(0);
static WORST_PASS_NANOS: AtomicU64 = AtomicU64::new(0);
static BLOCKS_WRITTEN: AtomicU64 = AtomicU64::new(0);
static TAKES: AtomicU64 = AtomicU64::new(0);
static LOW_TAKES: AtomicU64 = AtomicU64::new(0);
static DRY_TAKES: AtomicU64 = AtomicU64::new(0);
static INPUTS_LATE: AtomicU64 = AtomicU64::new(0);
static RINGS_LEFT_EMPTY: AtomicU64 = AtomicU64::new(0);
static RINGS_LEFT_EMPTY_ALL: AtomicU64 = AtomicU64::new(0);
static REFILLED_AT_TAKE: AtomicU64 = AtomicU64::new(0);

pub fn rings_left_empty() -> u64 {
    RINGS_LEFT_EMPTY_ALL.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct XmaStats {
    pub active: u32,
    pub passes: u64,
    pub total_ms: f64,
    pub worst_ms: f64,
    pub blocks: u64,
    pub takes: u64,
    pub low_takes: u64,
    pub dry_takes: u64,
    pub inputs_late: u64,
    pub joins_resumed: u64,
    pub joins_cold: u64,
    pub rings_left_empty: u64,
    pub refilled_at_take: u64,
}

pub fn take_stats() -> XmaStats {
    XmaStats {
        active: ACTIVE.load(Ordering::Relaxed),
        passes: PASSES.swap(0, Ordering::Relaxed),
        total_ms: PASS_NANOS.swap(0, Ordering::Relaxed) as f64 / 1e6,
        worst_ms: WORST_PASS_NANOS.swap(0, Ordering::Relaxed) as f64 / 1e6,
        blocks: BLOCKS_WRITTEN.swap(0, Ordering::Relaxed),
        takes: TAKES.swap(0, Ordering::Relaxed),
        low_takes: LOW_TAKES.swap(0, Ordering::Relaxed),
        dry_takes: DRY_TAKES.swap(0, Ordering::Relaxed),
        inputs_late: INPUTS_LATE.swap(0, Ordering::Relaxed),
        joins_resumed: JOINS_RESUMED.swap(0, Ordering::Relaxed),
        joins_cold: JOINS_COLD.swap(0, Ordering::Relaxed),
        rings_left_empty: RINGS_LEFT_EMPTY.swap(0, Ordering::Relaxed),
        refilled_at_take: REFILLED_AT_TAKE.swap(0, Ordering::Relaxed),
    }
}

#[derive(Clone, Copy)]
struct Context(*mut u32);

impl Context {
    fn get(self, word: usize) -> u32 {
        unsafe { self.0.add(word).read_volatile() }
    }

    fn set(self, word: usize, value: u32) {
        unsafe { self.0.add(word).write_volatile(value) }
    }

    fn field(self, word: usize, shift: u32, bits: u32) -> u32 {
        (self.get(word) >> shift) & ((1 << bits) - 1)
    }

    fn write_bits(self, word: usize, shift: u32, bits: u32, value: u32) {
        self.update_field(word, shift, bits, |_| value);
    }

    fn update_field(self, word: usize, shift: u32, bits: u32, f: impl Fn(u32) -> u32) {
        let mask = ((1u32 << bits) - 1) << shift;
        let change = |w: u32| (w & !mask) | ((f((w & mask) >> shift) << shift) & mask);
        if v2() {
            let atomic = unsafe { AtomicU32::from_ptr(self.0.add(word)) };
            let _ = atomic.fetch_update(Ordering::AcqRel, Ordering::Acquire, |w| Some(change(w)));
        } else {
            self.set(word, change(self.get(word)));
        }
    }

    fn channels(self) -> usize {
        1 + self.field(1, 29, 1) as usize
    }

    fn ring_empty(self) -> bool {
        let size = self.field(0, 22, 5).max(1);
        self.field(1, 31, 1) == 1 && self.field(0, 27, 5) % size == self.field(9, 0, 5) % size
    }
}

impl Xma {
    fn context(&self, index: u32) -> Option<Context> {
        ((index as usize) < self.voices.len() && self.array != 0)
            .then(|| Context((self.array + index as usize * 64) as *mut u32))
    }

    fn enable(&self, index: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        let slot = &self.voices[index as usize];
        context.write_bits(2, 26, 6, 0);
        if v2() {
            slot.pending.store(ENABLE_XMA, Ordering::Release);
            if let Some(mut voice) = slot.try_voice() {
                settle(index, context, slot, &mut voice);
            }
        } else {
            let mut voice = lock(&slot.voice);
            replace(index, context, slot, &mut voice, Some(start(index, context, slot)));
        }
        notify_decoder_thread();
    }

    fn disable(&self, index: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        let slot = &self.voices[index as usize];
        if v2() {
            slot.pending.store(DISABLE_XMA, Ordering::Release);
            if let Some(mut voice) = slot.try_voice() {
                settle(index, context, slot, &mut voice);
            }
        } else {
            let mut voice = lock(&slot.voice);
            replace(index, context, slot, &mut voice, None);
        }
    }

    fn consume_blocks(&self, index: u32, blocks: u32, now: u64) {
        self.consume_with(index, blocks, now, v2() && lead_ms() > 0);
    }

    fn consume_with(&self, index: u32, blocks: u32, now: u64, refill: bool) {
        let Some(context) = self.context(index) else {
            return;
        };
        let slot = &self.voices[index as usize];
        let size = context.field(0, 22, 5).max(1);
        let (write, read) = (context.field(0, 27, 5) % size, context.field(9, 0, 5) % size);
        let filled = match (write == read, context.field(1, 31, 1)) {
            (true, 0) => size,
            (true, _) => 0,
            (false, _) => (write + size - read) % size,
        };
        if v2() {
            context.update_field(9, 0, 5, |read| (read % size + blocks % size) % size);
            if blocks > 0 {
                context.write_bits(1, 31, 1, 1);
            }
            let mut refilled = 0;
            if refill
                && blocks > 0
                && let Some(mut voice) = slot.try_voice()
                && let Some(v) = &mut *voice
            {
                refilled = refill_from_queue(context, v, &slot.pending);
                slot.drained.store(v.ended && v.pcm.is_empty(), Ordering::Relaxed);
            }
            if refilled > 0 {
                REFILLED_AT_TAKE.fetch_add(u64::from(refilled), Ordering::Relaxed);
                slot.emptied_at.store(0, Ordering::Relaxed);
            } else if context.ring_empty() && !slot.drained.load(Ordering::Relaxed) {
                let emptied = &slot.emptied_at;
                let _ = emptied.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed);
            }
        } else {
            let _voice = lock(&slot.voice);
            let read = (context.field(9, 0, 5) + blocks % size) % size;
            context.write_bits(9, 0, 5, read);
            if blocks > 0 {
                context.write_bits(1, 31, 1, 1);
            }
        }
        slot.taken.fetch_add(u64::from(blocks), Ordering::Relaxed);
        slot.takes.fetch_add(1, Ordering::Relaxed);
        if blocks < size {
            slot.partial_takes.fetch_add(1, Ordering::Relaxed);
        }
        if !slot.drained.load(Ordering::Relaxed) {
            TAKES.fetch_add(1, Ordering::Relaxed);
            if filled * 2 < size {
                LOW_TAKES.fetch_add(1, Ordering::Relaxed);
            }
            if filled == 0 {
                DRY_TAKES.fetch_add(1, Ordering::Relaxed);
                slot.dry.fetch_add(1, Ordering::Relaxed);
            }
        }
        notify_decoder_thread();
    }

    fn pump(&self, busy: &mut Vec<(u32, usize)>) {
        let start = Instant::now();
        let pass = self.pass(Ahead::current(), realtime::now_ns(), busy, &mut decode);
        let took = start.elapsed();
        let nanos = took.as_nanos() as u64;
        ACTIVE.store(pass.active, Ordering::Relaxed);
        PASSES.fetch_add(1, Ordering::Relaxed);
        PASS_NANOS.fetch_add(nanos, Ordering::Relaxed);
        WORST_PASS_NANOS.fetch_max(nanos, Ordering::Relaxed);
        RINGS_LEFT_EMPTY.fetch_add(pass.rings_left_empty, Ordering::Relaxed);
        RINGS_LEFT_EMPTY_ALL.fetch_add(pass.rings_left_empty, Ordering::Relaxed);
        if took.as_millis() >= 4 {
            let ms = took.as_millis();
            tracing::debug!(active = pass.active, ms, "XMA decoding: a slow pass");
        }
    }

    fn pass(
        &self,
        ahead: Ahead,
        now: u64,
        busy: &mut Vec<(u32, usize)>,
        decode: &mut impl FnMut(Context, &mut XmaVoice) -> bool,
    ) -> Pass {
        let mut pass = Pass::default();
        let rings_first = ahead.rings_first();
        busy.clear();
        for index in 0..self.voices.len() as u32 {
            let Some(context) = self.context(index) else {
                continue;
            };
            let slot = &self.voices[index as usize];
            let mut voice = lock(&slot.voice);
            if v2() {
                settle(index, context, slot, &mut voice);
            }
            if let Some(v) = &mut *voice {
                let filled = fill_ring(index, context, v, slot, now, decode);
                pass.rings_left_empty += u64::from(filled.left_empty);
                if filled.full && v2() {
                    let want = ahead.samples(slot, context);
                    if rings_first {
                        busy.push((index, want));
                    } else {
                        decode_ahead(context, v, &slot.pending, want, usize::MAX, decode);
                    }
                }
                slot.drained.store(v.ended && v.pcm.is_empty(), Ordering::Relaxed);
                pass.active += 1;
            }
            if v2() {
                settle(index, context, slot, &mut voice);
            }
        }
        for _ in 0..LEAD_ROUNDS_MOST {
            if busy.is_empty() {
                break;
            }
            busy.retain(|&(index, want)| {
                let Some(context) = self.context(index) else {
                    return false;
                };
                let slot = &self.voices[index as usize];
                let mut voice = lock(&slot.voice);
                settle(index, context, slot, &mut voice);
                let keep = match &mut *voice {
                    Some(v) => {
                        let filled = fill_ring(index, context, v, slot, now, decode);
                        pass.rings_left_empty += u64::from(filled.left_empty);
                        let more = filled.full
                            && decode_ahead(context, v, &slot.pending, want, 1, decode);
                        slot.drained.store(v.ended && v.pcm.is_empty(), Ordering::Relaxed);
                        more && v.pcm.len() < want
                    }
                    None => false,
                };
                settle(index, context, slot, &mut voice);
                keep
            });
        }
        pass
    }
}

const LEAD_ROUNDS_MOST: usize = 32;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Pass {
    active: u32,
    rings_left_empty: u64,
}

fn start(index: u32, context: Context, slot: &Slot) -> XmaVoice {
    tracing::trace!(
        index,
        words = ?(0..10).map(|w| format!("{:08x}", context.get(w))).collect::<Vec<_>>(),
        "XMA voice: enabled"
    );
    slot.taken.store(0, Ordering::Relaxed);
    slot.takes.store(0, Ordering::Relaxed);
    slot.partial_takes.store(0, Ordering::Relaxed);
    slot.drained.store(false, Ordering::Relaxed);
    slot.dry.store(0, Ordering::Relaxed);
    slot.emptied_at.store(0, Ordering::Relaxed);
    let decoder = if v2() {
        resume_carry(context, context.channels(), rate(context))
    } else {
        None
    };
    if decoder.is_some() {
        tracing::trace!(index, "XMA voice: goes on from its overlap buffer");
    }
    XmaVoice {
        decoder,
        pcm: VecDeque::new(),
        skip: context.field(1, 24, 3) as usize * xma::SAMPLES_PER_SUBFRAME,
        ended: false,
        trace: Trace {
            since: Instant::now(),
            produced: 0,
            frames: 0,
            bad_frames: 0,
            peak: 0,
            ended_ms: None,
            stall_said: false,
        },
    }
}

fn settle(index: u32, context: Context, slot: &Slot, voice: &mut Option<XmaVoice>) {
    match slot.pending.swap(0, Ordering::AcqRel) {
        ENABLE_XMA => replace(index, context, slot, voice, Some(start(index, context, slot))),
        DISABLE_XMA => replace(index, context, slot, voice, None),
        _ => {}
    }
}

fn replace(index: u32, context: Context, slot: &Slot, voice: &mut Option<XmaVoice>, new: Option<XmaVoice>) {
    if let Some(old) = std::mem::replace(voice, new) {
        finished(index, context, slot, &old);
    }
}

fn finished(index: u32, context: Context, slot: &Slot, voice: &XmaVoice) {
    let t = &voice.trace;
    let taken = slot.taken.load(Ordering::Relaxed) as usize * PCM_SAMPLES_PER_BLOCK / context.channels();
    {
        static SAID: AtomicU32 = AtomicU32::new(0);
        if (t.bad_frames > 0 || t.peak == 0) && SAID.fetch_add(1, Ordering::Relaxed) < 200 {
            tracing::debug!(
                index,
                ms = t.since.elapsed().as_millis(),
                produced = t.produced,
                frames = t.frames,
                bad_frames = t.bad_frames,
                peak = t.peak,
                input_ended_ms = ?t.ended_ms,
                "XMA voice: disabled with bad frames or no sound"
            );
        }
    }
    tracing::trace!(
        index,
        ms = t.since.elapsed().as_millis(),
        produced = t.produced,
        taken,
        takes = slot.takes.load(Ordering::Relaxed),
        partial_takes = slot.partial_takes.load(Ordering::Relaxed),
        frames = t.frames,
        bad_frames = t.bad_frames,
        peak = t.peak,
        input_ended_ms = ?t.ended_ms,
        read_bit = context.field(2, 0, 26),
        input_bits = context.field(0, 0, 12) * xma::PACKET_SIZE as u32 * 8,
        "XMA voice: disabled"
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Filled {
    full: bool,
    left_empty: bool,
}

fn fill_ring(
    index: u32,
    context: Context,
    voice: &mut XmaVoice,
    slot: &Slot,
    now: u64,
    decode: &mut impl FnMut(Context, &mut XmaVoice) -> bool,
) -> Filled {
    let size = context.field(0, 22, 5);
    if size == 0 {
        return Filled { full: false, left_empty: false };
    }
    let t = &mut voice.trace;
    if voice.ended
        && voice.pcm.is_empty()
        && !t.stall_said
        && t.ended_ms.is_some_and(|ended| t.since.elapsed().as_millis() > ended + 1000)
    {
        t.stall_said = true;
        tracing::debug!(
            index,
            produced = t.produced,
            frames = t.frames,
            bad_frames = t.bad_frames,
            input_ended_ms = ?t.ended_ms,
            read_bit = context.field(2, 0, 26),
            input_bits = context.field(0, 0, 12) * xma::PACKET_SIZE as u32 * 8,
            "XMA voice: input used up and still enabled 1 s later (expected 0)"
        );
    }
    let emptied = slot.emptied_at.load(Ordering::Relaxed);
    let left_empty = emptied != 0
        && context.ring_empty()
        && !(voice.ended && voice.pcm.is_empty())
        && now.saturating_sub(emptied) > realtime::MIXER_PERIOD_NS;
    if emptied != 0 {
        let _ = slot.emptied_at.compare_exchange(emptied, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
    let v2 = v2();
    let full = loop {
        if context.field(1, 31, 1) != 1 {
            break true;
        }
        if v2 && slot.pending.load(Ordering::Acquire) != 0 {
            break false;
        }
        let mut empty_steps = 0u32;
        let mut gave_up = false;
        while voice.pcm.len() < PCM_SAMPLES_PER_BLOCK {
            let before = voice.pcm.len();
            if !decode(context, voice) {
                gave_up = voice.pcm.is_empty();
                break;
            }
            if voice.pcm.len() == before {
                empty_steps += 1;
                if empty_steps > 16 {
                    gave_up = true;
                    break;
                }
            } else {
                empty_steps = 0;
            }
        }
        if gave_up || !write_block(context, voice, size) {
            break false;
        }
    };
    Filled { full, left_empty }
}

fn decode_ahead(
    context: Context,
    voice: &mut XmaVoice,
    pending: &AtomicU32,
    want: usize,
    most: usize,
    decode: &mut impl FnMut(Context, &mut XmaVoice) -> bool,
) -> bool {
    let mut decoded = 0;
    while decoded < most && voice.pcm.len() < want && pending.load(Ordering::Acquire) == 0 {
        if !decode(context, voice) {
            break;
        }
        decoded += 1;
    }
    decoded > 0
}

fn write_block(context: Context, voice: &mut XmaVoice, size: u32) -> bool {
    let v2 = v2();
    let mut write = context.field(0, 27, 5);
    if v2 {
        write %= size;
    }
    let address = context.get(7) as usize + write as usize * XMA_BLOCK_SIZE;
    let Some(out) = heap_bytes(address as u32, XMA_BLOCK_SIZE) else {
        return false;
    };
    for pair in out.as_chunks_mut::<2>().0 {
        let sample = voice.pcm.pop_front().unwrap_or(0);
        voice.trace.peak = voice.trace.peak.max(sample.saturating_abs());
        pair.copy_from_slice(&sample.to_le_bytes());
    }
    voice.trace.produced += PCM_SAMPLES_PER_BLOCK / context.channels();
    BLOCKS_WRITTEN.fetch_add(1, Ordering::Relaxed);
    let write = (write + 1) % size;
    context.write_bits(0, 27, 5, write);
    if v2 {
        if write == context.field(9, 0, 5) % size {
            context.write_bits(1, 31, 1, 0);
            if write != context.field(9, 0, 5) % size {
                context.write_bits(1, 31, 1, 1);
            }
        }
    } else if write == context.field(9, 0, 5) {
        context.write_bits(1, 31, 1, 0);
    }
    true
}

fn refill_from_queue(context: Context, voice: &mut XmaVoice, pending: &AtomicU32) -> u32 {
    let size = context.field(0, 22, 5);
    if size == 0 {
        return 0;
    }
    let mut written = 0;
    while context.field(1, 31, 1) == 1
        && pending.load(Ordering::Acquire) == 0
        && (voice.pcm.len() >= PCM_SAMPLES_PER_BLOCK || (voice.ended && !voice.pcm.is_empty()))
        && write_block(context, voice, size)
    {
        written += 1;
    }
    written
}

fn decode(context: Context, voice: &mut XmaVoice) -> bool {
    let valid = context.field(0, 20, 2);
    if voice.ended {
        if !v2() || valid == 0 {
            return false;
        }
        voice.ended = false;
        if voice.pcm.is_empty() && context.ring_empty() {
            INPUTS_LATE.fetch_add(1, Ordering::Relaxed);
        }
        if context.field(2, 26, 5) == STATUS_INPUTS_EXHAUSTED {
            context.write_bits(2, 26, 6, 0);
        }
    }
    let channels = context.channels();
    let mut current = context.field(4, 31, 1);
    if valid & (1 << current) == 0 {
        if valid & (1 << (1 - current)) == 0 {
            if let Some(decoder) = &mut voice.decoder
                && !(v2() && save_carry(context, decoder))
            {
                let mut tail = Vec::new();
                decoder.flush(&mut tail);
                voice.pcm.extend(tail);
            }
            voice.ended = true;
            voice.trace.ended_ms = Some(voice.trace.since.elapsed().as_millis());
            context.write_bits(2, 26, 5, STATUS_INPUTS_EXHAUSTED);
            context.write_bits(2, 31, 1, 1);
            return !voice.pcm.is_empty();
        }
        current = 1 - current;
        context.write_bits(4, 31, 1, current);
        context.write_bits(2, 0, 26, 0);
    }
    let (address, packets) = match current {
        0 => (context.get(5), context.field(0, 0, 12)),
        _ => (context.get(6), context.field(1, 0, 12)),
    };
    let Some(data) = heap_bytes(address & !0x7ff, packets as usize * xma::PACKET_SIZE) else {
        context.write_bits(0, 20 + current, 1, 0);
        return true;
    };
    let mut at = context.field(2, 0, 26) as usize;
    if at < 32 {
        at = 32 + xma::read_packet_header(data, 0).map_or(0, |p| p.first_frame_bit as usize);
    }
    let Some(frame) = xma::collect_frame(data, at) else {
        context.write_bits(0, 20 + current, 1, 0);
        return true;
    };
    let decoder = voice
        .decoder
        .get_or_insert_with(|| xma::FrameDecoder::new(channels, rate(context)));
    let mut pcm = Vec::with_capacity(xma::SAMPLES_PER_FRAME * channels);
    voice.trace.frames += 1;
    if let Err(e) = decoder.decode_frame(&frame.data, frame.bits, &mut pcm) {
        voice.trace.bad_frames += 1;
        if voice.trace.bad_frames <= 2 {
            tracing::debug!(
                at,
                bits = frame.bits,
                head = ?&frame.data[..frame.data.len().min(8)],
                %e,
                "XMA frame: did not decode"
            );
        }
    }
    let mut next = frame.next.unwrap_or(0);
    let loops = context.field(0, 12, 8);
    let loop_end = context.field(4, 0, 26) as usize;
    let ends_loop = loop_end != 0
        && (frame.start == loop_end
            || (frame.start < loop_end && frame.next.is_none_or(|n| loop_end < n)));
    let mut next_skip = None;
    if loops > 0 && ends_loop {
        let keep = (context.field(1, 12, 2) as usize + 1) * xma::SAMPLES_PER_SUBFRAME * channels;
        pcm.truncate(keep);
        next = context.field(3, 0, 26) as usize;
        next_skip = Some(context.field(1, 17, 3) as usize * xma::SAMPLES_PER_SUBFRAME);
        if loops != 255 {
            context.write_bits(0, 12, 8, loops - 1);
        }
    }
    let skip = (voice.skip * channels).min(pcm.len());
    voice.skip -= skip / channels;
    voice.pcm.extend(&pcm[skip..]);
    if let Some(skip) = next_skip {
        voice.skip = skip;
    }
    if next == 0 {
        context.write_bits(0, 20 + current, 1, 0);
    }
    context.write_bits(2, 0, 26, next as u32);
    true
}

fn notify_decoder_thread() {
    static DECODER_THREAD: OnceLock<std::thread::Thread> = OnceLock::new();
    DECODER_THREAD
        .get_or_init(|| {
            let realtime = realtime_host::on();
            let priority = realtime::decoder_priority(realtime, std::env::var("KELVAROQ_XMA_PRIORITY").ok().as_deref());
            tracing::info!(priority, realtime, "XMA decoder: thread started (KELVAROQ_XMA_PRIORITY, KELVAROQ_AUDIO_REALTIME)");
            std::thread::Builder::new()
                .name("kelvaroq XMA decoder".into())
                .spawn(move || {
                    let mut task = realtime_host::decoder("the XMA decoder", priority);
                    let mut busy = Vec::new();
                    loop {
                        task.retry();
                        xma().pump(&mut busy);
                        std::thread::park_timeout(std::time::Duration::from_millis(2));
                    }
                })
                .map_or_else(|_| std::thread::current(), |h| h.thread().clone())
        })
        .unpark();
}

fn run_xma_command(command: u32, word: impl Fn(usize) -> Option<u32>) -> bool {
    let xma = xma();
    match command {
        ENABLE_XMA => xma.enable(word(0).unwrap_or(u32::MAX)),
        DISABLE_XMA => xma.disable(word(0).unwrap_or(u32::MAX)),
        ENABLE_XMAS | DISABLE_XMAS => {
            for i in 0..xma.voices.len() as u32 {
                if word(i as usize / 32).unwrap_or(0) & (1 << (i % 32)) != 0 {
                    match command {
                        ENABLE_XMAS => xma.enable(i),
                        _ => xma.disable(i),
                    }
                }
            }
        }
        ADVANCE_XMA_READ => {
            realtime_host::note_caller(realtime_host::Caller::XmaConsume);
            let now = realtime_host::mixer_consume();
            xma.consume_blocks(word(0).unwrap_or(u32::MAX), word(1).unwrap_or(0), now)
        }
        _ => return false,
    }
    true
}

const LOAD_FLOWGRAPH: u32 = 1;
const REGISTER_MESSAGES: u32 = 2;
const UNREGISTER_MESSAGES: u32 = 3;

const FLOWGRAPH_COMPLETED: u32 = 0x02;
const COMMAND_COMPLETED: u32 = 0x10;
const DISCONNECTED: u32 = 0x80;

const FRAMES_PER_SECOND: u64 = 375;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Message {
    kind: u32,
    dropped: u32,
    usec: u32,
    data: [u8; 16],
}

struct State {
    connected: bool,
    mask: u32,
    messages: VecDeque<Message>,
    capacity: usize,
    dropped: u32,
    since: Instant,
}

impl State {
    fn usec(&self) -> u64 {
        self.since.elapsed().as_micros() as u64
    }

    fn frame(&self) -> u32 {
        (self.usec() * FRAMES_PER_SECOND / 1_000_000) as u32
    }

    fn post(&mut self, kind: u32, data: &[u8]) {
        if self.mask & kind == 0 {
            return;
        }
        if self.messages.len() >= self.capacity {
            self.dropped = self.dropped.saturating_add(1);
            tracing::trace!(kind, dropped = self.dropped, "audio coprocessor: message dropped");
            return;
        }
        let mut message = Message {
            kind,
            dropped: std::mem::take(&mut self.dropped),
            usec: self.usec() as u32,
            data: [0; 16],
        };
        message.data[..data.len()].copy_from_slice(data);
        self.messages.push_back(message);
    }
}

#[repr(C)]
pub struct Acp {
    vtable: &'static AcpCallTable,
    state: Mutex<State>,
}

#[repr(C)]
struct AcpCallTable {
    connect: extern "system" fn(*mut Acp, u32, u32) -> HRESULT,
    disconnect: extern "system" fn(*mut Acp) -> HRESULT,
    submit: extern "system" fn(*mut Acp, u32, u64, u32, *const c_void, u32) -> HRESULT,
    dequeue_message: extern "system" fn(*mut Acp, *mut Message) -> bool,
    count_messages: extern "system" fn(*mut Acp) -> u32,
    release: extern "system" fn(*mut Acp),
}

static ACP_CALLS: AcpCallTable = AcpCallTable {
    connect,
    disconnect,
    submit,
    dequeue_message,
    count_messages,
    release,
};

fn state(this: *mut Acp) -> MutexGuard<'static, State> {
    lock(unsafe { &(*this).state })
}

extern "system" fn connect(this: *mut Acp, commands: u32, messages: u32) -> HRESULT {
    if commands == 0 {
        return E_INVALIDARG;
    }
    let mut state = state(this);
    state.connected = true;
    state.capacity = messages as usize;
    S_OK
}

extern "system" fn disconnect(this: *mut Acp) -> HRESULT {
    let mut state = state(this);
    if !state.connected {
        return E_FAIL;
    }
    state.post(DISCONNECTED, &[]);
    state.connected = false;
    S_OK
}

extern "system" fn submit(
    this: *mut Acp,
    command: u32,
    id: u64,
    _frame: u32,
    data: *const c_void,
    notification: u32,
) -> HRESULT {
    static SEEN: Mutex<u64> = Mutex::new(0);
    if command < 64 && *lock(&SEEN) & 1 << command == 0 {
        *lock(&SEEN) |= 1 << command;
        tracing::debug!(command, "audio coprocessor: first command of this kind");
    }
    let mut state = state(this);
    let word = |at: usize| -> Option<u32> {
        (!data.is_null()).then(|| unsafe { data.cast::<u32>().add(at).read_unaligned() })
    };
    match command {
        REGISTER_MESSAGES => state.mask |= word(0).unwrap_or(0),
        UNREGISTER_MESSAGES => state.mask &= !word(0).unwrap_or(0),
        LOAD_FLOWGRAPH => {
            let flowgraph = word(1).unwrap_or(0);
            state.post(FLOWGRAPH_COMPLETED, &flowgraph.to_le_bytes());
        }
        _ if run_xma_command(command, word) => {}
        _ => {}
    }
    if id != 0 {
        let mut done = [0u8; 16];
        done[..4].copy_from_slice(&command.to_le_bytes());
        done[4..12].copy_from_slice(&id.to_le_bytes());
        done[12..].copy_from_slice(&state.frame().to_le_bytes());
        state.post(COMMAND_COMPLETED, &done);
    }
    if notification != 0
        && let Some(word) = host_address_of(notification)
    {
        unsafe { word.cast::<u32>().write_volatile(1) };
    }
    S_OK
}

extern "system" fn dequeue_message(this: *mut Acp, out: *mut Message) -> bool {
    let Some(message) = state(this).messages.pop_front() else {
        return false;
    };
    if !out.is_null() {
        unsafe { out.write_unaligned(message) };
    }
    true
}

extern "system" fn count_messages(this: *mut Acp) -> u32 {
    state(this).messages.len() as u32
}

extern "system" fn release(this: *mut Acp) {
    drop(unsafe { Box::from_raw(this) });
}

pub extern "system" fn AcpHalCreate(out: *mut *mut Acp) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    super::health::start();
    let acp = Box::new(Acp {
        vtable: &ACP_CALLS,
        state: Mutex::new(State {
            connected: false,
            mask: 0,
            messages: VecDeque::new(),
            capacity: 0,
            dropped: 0,
            since: Instant::now(),
        }),
    });
    unsafe { out.write(Box::into_raw(acp)) };
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "audio",
        dlls: &["acphal.dll"],
        exports: vec![
            hle_export!(AcpHalAllocateShapeContexts),
            hle_export!(AcpHalReleaseShapeContexts),
            hle_export!(AcpHalCreate),
            hle_export!(ApuAlloc),
            hle_export!(ApuCreateHeap),
            hle_export!(ApuFree),
            hle_export!(ApuIsVirtualAddressValid),
            hle_export!(ApuMapApuAddress),
            hle_export!(ApuMapVirtualAddress),
        ],
    }
}
