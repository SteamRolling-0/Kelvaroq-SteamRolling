// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use opus_pure::OpusDecoder;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

use super::offload;
use crate::modules::system::xasync::E_INVALIDARG;
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;
const QUEUE_FULL: HRESULT = 0x8AC8_1000_u32 as i32;
pub(crate) const PENDING_RESULTS: HRESULT = 0x8AC8_1001_u32 as i32;
const INVALID_COMMAND: HRESULT = 0x8AC8_1002_u32 as i32;
const INVALID_STREAM: HRESULT = 0x8AC8_1003_u32 as i32;
const ALREADY_ACTIVE: HRESULT = 0x8AC8_1005_u32 as i32;
const BAD_PACKET: HRESULT = 0x8AC8_1008_u32 as i32;

const KIND_OPUS_DECODE: u32 = 1;

const ACTIVATE: u32 = 1;
const DEACTIVATE: u32 = 2;
const PROCESS: u32 = 3;
const NOTIFY: u32 = 4;
const RESET: u32 = 5;

const OPT_SIGNAL_EVENT: u32 = 1;
const OPT_PLANAR_STEREO: u32 = 4;
const OPT_RESULT_EVENT: u32 = 8;

const MAX_FRAMES: usize = 5760;

#[repr(C)]
pub struct ConnectParams {
    process: u32,
    streams: u32,
    commands_per_stream: u32,
    memory: u32,
    frames_per_output: u32,
    options: u32,
}

#[repr(C)]
pub struct ConnectReply {
    memory: *mut c_void,
    result_event: HANDLE,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct CommandHeader {
    kind: u32,
    stream: u32,
    sequence: u32,
    options: u32,
    context: u64,
}

#[repr(C, packed)]
struct ActivateCommand {
    id: CommandHeader,
    channels: u32,
    init_length: u32,
    init: *const c_void,
    start_pitch: f32,
    processing_length: u32,
    processing: *mut c_void,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Process {
    id: CommandHeader,
    pitch_ramp: f32,
    target_pitch: f32,
    first_frame: u32,
    frame_count: u32,
    input_length: u32,
    input: *const u8,
    output_length: u32,
    output: *mut u8,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct CommandResult {
    id: CommandHeader,
    state: u32,
    state_data: u64,
    usec: u64,
    error: HRESULT,
    frames: u32,
    output_length: u32,
    output: *mut u8,
    pitch: f32,
    input_length: u32,
    input: *const u8,
}

unsafe impl Send for CommandResult {}

pub struct ApuConnection {
    memory: *mut u8,
    layout: Layout,
    per_stream: u32,
    offload: bool,
    shared: Arc<Shared>,
    lanes: Box<[Arc<StreamLane>]>,
}

struct Shared {
    event: usize,
    options: u32,
    results: Mutex<Results>,
}

struct Results {
    entries: VecDeque<Entry>,
    first: u64,
    queued: Vec<u32>,
    commands: u32,
    dequeued: u32,
}

struct Entry {
    result: CommandResult,
    ready: bool,
    signal: bool,
    signalled: bool,
}

struct StreamLane {
    shared: Arc<Shared>,
    decoder: Mutex<Option<OpusDecoder>>,
    jobs: offload::Jobs<Job>,
}

struct Job {
    ordinal: u64,
    command: Command,
    result: CommandResult,
}

#[derive(Clone, Copy)]
enum Command {
    Activate { channels: u32 },
    Deactivate,
    Reset,
    Notify,
    Process(Process),
}

unsafe impl Send for Job {}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn offload_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = offload::read_switch("KELVAROQ_OPUS_OFFLOAD");
        tracing::info!(
            on,
            "audio decoder: Opus decoded off the title's threads (KELVAROQ_OPUS_OFFLOAD)"
        );
        on
    })
}

static POOL: offload::Pool = offload::Pool::new("Opus decoder", 4, 4);

pub extern "system" fn XApuConnect(
    input: *const ConnectParams,
    output: *mut ConnectReply,
    handle: *mut *mut ApuConnection,
) -> HRESULT {
    connect(input, output, handle, offload_on())
}

fn connect(
    input: *const ConnectParams,
    output: *mut ConnectReply,
    handle: *mut *mut ApuConnection,
    offload: bool,
) -> HRESULT {
    if input.is_null() || output.is_null() || handle.is_null() {
        return E_INVALIDARG;
    }
    let input = unsafe { &*input };
    if !(1..=500).contains(&input.streams)
        || !(1..=16).contains(&input.commands_per_stream)
        || input.memory == 0
    {
        return E_INVALIDARG;
    }
    if input.process != KIND_OPUS_DECODE {
        tracing::warn!(
            process = input.process,
            "audio decoder: processing kind not implemented"
        );
        return E_NOTIMPL;
    }
    if input.frames_per_output != 0 {
        return E_INVALIDARG;
    }
    let Ok(layout) = Layout::from_size_align(input.memory as usize, 16) else {
        return E_INVALIDARG;
    };
    let memory = kelvaroq_gpu::heap::system_alloc_zeroed(layout);
    if memory.is_null() {
        return E_OUTOFMEMORY;
    }
    super::resident::track(memory, layout.size(), super::resident::Kind::Opus);
    let event = if input.options & OPT_RESULT_EVENT != 0 {
        unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) }
    } else {
        std::ptr::null_mut()
    };
    let streams = input.streams as usize;
    tracing::debug!(
        streams,
        memory = input.memory,
        options = input.options,
        offload,
        "audio decoder: connected"
    );
    let shared = Arc::new(Shared {
        event: event as usize,
        options: input.options,
        results: Mutex::new(Results {
            entries: VecDeque::new(),
            first: 0,
            queued: vec![0; streams],
            commands: 0,
            dequeued: 0,
        }),
    });
    let lanes = (0..streams)
        .map(|_| {
            Arc::new(StreamLane {
                shared: shared.clone(),
                decoder: Mutex::new(None),
                jobs: offload::Jobs::default(),
            })
        })
        .collect();
    let connection = Box::new(ApuConnection {
        memory,
        layout,
        per_stream: input.commands_per_stream,
        offload,
        shared,
        lanes,
    });
    unsafe {
        output.write(ConnectReply {
            memory: memory.cast(),
            result_event: event,
        });
        handle.write(Box::into_raw(connection));
    }
    S_OK
}

pub extern "system" fn XApuDisconnect(handle: *mut ApuConnection) -> HRESULT {
    if handle.is_null() {
        return E_INVALIDARG;
    }
    let connection = unsafe { Box::from_raw(handle) };
    for lane in &connection.lanes {
        lane.jobs.wait_below(0, "an Opus connection's close");
    }
    if connection.shared.event != 0 {
        unsafe { CloseHandle(connection.shared.event as HANDLE) };
    }
    super::resident::untrack(connection.memory);
    unsafe { std::alloc::dealloc(connection.memory, connection.layout) };
    S_OK
}

pub extern "system" fn XApuEnqueueCommand(
    handle: *mut ApuConnection,
    command: *const CommandHeader,
    total: *mut u32,
) -> HRESULT {
    if handle.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    let (connection, id) = unsafe { (&*handle, command.read_unaligned()) };
    let read = match id.kind {
        ACTIVATE => Command::Activate {
            channels: unsafe { command.cast::<ActivateCommand>().read_unaligned() }.channels,
        },
        DEACTIVATE => Command::Deactivate,
        RESET => Command::Reset,
        NOTIFY => Command::Notify,
        PROCESS => Command::Process(unsafe { command.cast::<Process>().read_unaligned() }),
        _ => return INVALID_COMMAND,
    };
    let stream = id.stream as usize;
    let Some(lane) = connection.lanes.get(stream) else {
        return INVALID_STREAM;
    };
    if matches!(read, Command::Process(_)) {
        super::realtime_host::note_caller(super::realtime_host::Caller::OpusDecode);
    }
    let shared = &connection.shared;
    let mut results = lock(&shared.results);
    if results.queued[stream] >= connection.per_stream {
        return QUEUE_FULL;
    }
    let ordinal = results.first + results.entries.len() as u64;
    let mut result = CommandResult {
        id,
        state: 0,
        state_data: 0,
        usec: 0,
        error: S_OK,
        frames: 0,
        output_length: 0,
        output: std::ptr::null_mut(),
        pitch: 1.0,
        input_length: 0,
        input: std::ptr::null(),
    };
    results.entries.push_back(Entry {
        result,
        ready: false,
        signal: id.options & OPT_SIGNAL_EVENT != 0,
        signalled: false,
    });
    results.queued[stream] += 1;
    results.commands = results.commands.wrapping_add(1);
    if !total.is_null() {
        unsafe { total.write(results.commands) };
    }
    if connection.offload {
        if lane.jobs.push(Job {
            ordinal,
            command: read,
            result,
        }) {
            POOL.schedule(lane.clone());
        }
        return S_OK;
    }
    run(lane, &read, &mut result);
    let fire = results.store(ordinal, result);
    drop(results);
    shared.fire(fire);
    S_OK
}

impl offload::Lane for StreamLane {
    fn run_one(&self) -> bool {
        if let Some(Job {
            ordinal,
            command,
            mut result,
        }) = self.jobs.pop()
        {
            OFFLOADED.fetch_add(1, Ordering::Relaxed);
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(self, &command, &mut result);
            }));
            if ran.is_err() {
                odd(
                    "Opus stream: a command panicked on its thread",
                    result.id.stream as usize,
                    format_args!(""),
                );
                result.error = BAD_PACKET;
            }
            self.shared.complete(ordinal, result);
        }
        self.jobs.finish()
    }
}

fn run(lane: &StreamLane, command: &Command, result: &mut CommandResult) {
    let stream = { result.id.stream } as usize;
    let mut decoder = lock(&lane.decoder);
    match *command {
        Command::Activate { channels } => {
            tracing::trace!(stream, channels, "Opus stream: activated");
            result.error = if decoder.is_some() {
                ALREADY_ACTIVE
            } else {
                match OpusDecoder::new(48_000, channels as usize) {
                    Ok(d) if (1..=2).contains(&channels) => {
                        *decoder = Some(d);
                        S_OK
                    }
                    _ => {
                        odd(
                            "Opus stream: activation refused",
                            stream,
                            format_args!("channels={channels}"),
                        );
                        E_INVALIDARG
                    }
                }
            };
        }
        Command::Deactivate => *decoder = None,
        Command::Reset => {
            if let Some(d) = decoder.as_mut() {
                let _ = d.reset_state();
            }
        }
        Command::Notify => {}
        Command::Process(command) => match decoder.as_mut() {
            Some(d) => {
                let begun = Instant::now();
                process(d, lane.shared.options, &command, result);
                let nanos = begun.elapsed().as_nanos() as u64;
                PACKETS.fetch_add(1, Ordering::Relaxed);
                DECODE_NANOS.fetch_add(nanos, Ordering::Relaxed);
                WORST_NANOS.fetch_max(nanos, Ordering::Relaxed);
            }
            None => {
                odd(
                    "Opus stream: packet for a stream not active",
                    stream,
                    format_args!(""),
                );
                result.error = INVALID_STREAM;
            }
        },
    }
}

impl Results {
    fn store(&mut self, ordinal: u64, result: CommandResult) -> bool {
        let Some(entry) = ordinal
            .checked_sub(self.first)
            .and_then(|i| self.entries.get_mut(i as usize))
        else {
            return false;
        };
        entry.result = result;
        entry.ready = true;
        let mut fire = false;
        for entry in self.entries.iter_mut().take_while(|e| e.ready) {
            if entry.signal && !entry.signalled {
                entry.signalled = true;
                fire = true;
            }
        }
        fire
    }
}

impl Shared {
    fn complete(&self, ordinal: u64, result: CommandResult) {
        let fire = lock(&self.results).store(ordinal, result);
        self.fire(fire);
    }

    fn fire(&self, fire: bool) {
        if fire && self.event != 0 {
            unsafe { SetEvent(self.event as HANDLE) };
        }
    }
}

static PACKETS: AtomicU64 = AtomicU64::new(0);
static DECODE_NANOS: AtomicU64 = AtomicU64::new(0);
static WORST_NANOS: AtomicU64 = AtomicU64::new(0);
static OFFLOADED: AtomicU64 = AtomicU64::new(0);
static STILL_RUNNING: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, Default)]
pub struct OpusStats {
    pub packets: u64,
    pub total_ms: f64,
    pub worst_ms: f64,
    pub offloaded: u64,
    pub still_running: u64,
}

pub fn take_stats() -> OpusStats {
    OpusStats {
        packets: PACKETS.swap(0, Ordering::Relaxed),
        total_ms: DECODE_NANOS.swap(0, Ordering::Relaxed) as f64 / 1e6,
        worst_ms: WORST_NANOS.swap(0, Ordering::Relaxed) as f64 / 1e6,
        offloaded: OFFLOADED.swap(0, Ordering::Relaxed),
        still_running: STILL_RUNNING.swap(0, Ordering::Relaxed),
    }
}

fn process(decoder: &mut OpusDecoder, options: u32, command: &Process, result: &mut CommandResult) {
    let channels = decoder.channels();
    let (input, input_length) = (command.input, command.input_length);
    let (output, output_length) = (command.output, command.output_length);
    result.input = input;
    result.input_length = input_length;
    result.output = output;
    if input.is_null() || output.is_null() || input_length == 0 {
        result.error = E_INVALIDARG;
        return;
    }
    let packet = unsafe { std::slice::from_raw_parts(input, input_length as usize) };
    let mut pcm = vec![0f32; MAX_FRAMES * channels];
    let decoded = match decoder.decode(packet, MAX_FRAMES, &mut pcm) {
        Ok(n) => n,
        Err(e) => {
            odd(
                "Opus stream: packet did not decode",
                command.id.stream as usize,
                format_args!("bytes={input_length} {e:?}"),
            );
            result.error = BAD_PACKET;
            return;
        }
    };
    let first = (command.first_frame as usize).min(decoded);
    let frames = (decoded - first)
        .min(command.frame_count as usize)
        .min(output_length as usize / (4 * channels));
    let kept = &pcm[first * channels..(first + frames) * channels];
    let out = unsafe { std::slice::from_raw_parts_mut(output.cast::<f32>(), frames * channels) };
    if options & OPT_PLANAR_STEREO != 0 && channels == 2 {
        for (i, frame) in kept.as_chunks::<2>().0.iter().enumerate() {
            (out[i], out[frames + i]) = (frame[0], frame[1]);
        }
    } else {
        out.copy_from_slice(kept);
    }
    result.frames = frames as u32;
    result.output_length = (frames * channels * 4) as u32;
    if frames == 0 {
        odd(
            "Opus stream: packet gave no frames",
            command.id.stream as usize,
            format_args!(
                "decoded={decoded} first_frame={} frame_count={} output_bytes={output_length}",
                { command.first_frame },
                { command.frame_count }
            ),
        );
    }
}

fn odd(what: &'static str, stream: usize, detail: std::fmt::Arguments) {
    static SAID: Mutex<Vec<(&'static str, u32)>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let count = match said.iter_mut().find(|(w, _)| *w == what) {
        Some((_, n)) => n,
        None => {
            said.push((what, 0));
            &mut said.last_mut().expect("pushed").1
        }
    };
    *count += 1;
    if *count <= 20 || count.is_power_of_two() {
        tracing::debug!(stream, count = *count, "{what}: {detail}");
    }
}

pub extern "system" fn XApuDequeueResult(
    handle: *mut ApuConnection,
    out: *mut CommandResult,
) -> HRESULT {
    if handle.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    let mut results = lock(&unsafe { &*handle }.shared.results);
    match results.entries.front() {
        Some(entry) if entry.ready => {}
        Some(_) => {
            STILL_RUNNING.fetch_add(1, Ordering::Relaxed);
            return PENDING_RESULTS;
        }
        None => return PENDING_RESULTS,
    }
    let Some(Entry { result, .. }) = results.entries.pop_front() else {
        return PENDING_RESULTS;
    };
    results.first += 1;
    let stream = result.id.stream as usize;
    results.queued[stream] -= 1;
    results.dequeued = results.dequeued.wrapping_add(1);
    unsafe { out.write_unaligned(result) };
    S_OK
}

pub extern "system" fn XApuGetResultCount(handle: *mut ApuConnection, total: *mut u32) -> u32 {
    if handle.is_null() {
        return 0;
    }
    let results = lock(&unsafe { &*handle }.shared.results);
    if !total.is_null() {
        unsafe { total.write(results.dequeued) };
    }
    results.entries.iter().take_while(|e| e.ready).count() as u32
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "apu",
        dlls: &["xapu.dll"],
        exports: vec![
            hle_export!(XApuConnect),
            hle_export!(XApuDisconnect),
            hle_export!(XApuEnqueueCommand),
            hle_export!(XApuDequeueResult),
            hle_export!(XApuGetResultCount),
        ],
    }
}
