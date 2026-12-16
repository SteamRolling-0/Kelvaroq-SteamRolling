// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use super::offload;

use crate::modules::system::xasync::E_INVALIDARG;
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

mod convolve;

fn gain() -> f32 {
    static GAIN: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *GAIN.get_or_init(|| {
        std::env::var("KELVAROQ_DSP_GAIN")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|g| g.is_finite() && *g >= 0.0)
            .unwrap_or(2.0)
    })
}

static BLOCKS: AtomicU64 = AtomicU64::new(0);
static NANOS: AtomicU64 = AtomicU64::new(0);
static WORST_NANOS: AtomicU64 = AtomicU64::new(0);
static COMPUTED_STREAMS: AtomicU32 = AtomicU32::new(0);
static OFFLOADED: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static WAITED: AtomicU64 = AtomicU64::new(0);

const IN_FLIGHT_MOST: usize = 2;

fn offload_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = offload::read_switch("KELVAROQ_DSP_OFFLOAD");
        tracing::info!(
            on,
            "audio DSP: convolution off the title's threads (KELVAROQ_DSP_OFFLOAD)"
        );
        on
    })
}

static POOL: offload::Pool = offload::Pool::new("DSP convolver", 8, 2);

#[derive(Debug, Clone, Copy, Default)]
pub struct DspStats {
    pub streams: u32,
    pub blocks: u64,
    pub total_ms: f64,
    pub worst_ms: f64,
    pub offloaded: u64,
    pub late: u64,
    pub waited: u64,
}

pub fn take_stats() -> DspStats {
    DspStats {
        streams: COMPUTED_STREAMS.load(Ordering::Relaxed),
        blocks: BLOCKS.swap(0, Ordering::Relaxed),
        total_ms: NANOS.swap(0, Ordering::Relaxed) as f64 / 1e6,
        worst_ms: WORST_NANOS.swap(0, Ordering::Relaxed) as f64 / 1e6,
        offloaded: OFFLOADED.swap(0, Ordering::Relaxed),
        late: LATE.swap(0, Ordering::Relaxed),
        waited: WAITED.swap(0, Ordering::Relaxed),
    }
}

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

const KIND_CONVOLUTION: u32 = 1;
const STEREO_ONLY_OPTIONS: u32 = 2 | 8;
const NO_CONVOLUTION_OPTION: u32 = 4;

pub struct Dsp {
    max_streams: u32,
    active: Mutex<u32>,
    base: usize,
}

#[repr(C, packed)]
pub struct StreamDesc {
    kind: u32,
    options: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    ir: *const f32,
}

#[repr(C)]
pub struct Status {
    submitted: AtomicU32,
    completed: AtomicU32,
    reserved: AtomicU32,
    result: AtomicI32,
}

const _: () = {
    assert!(size_of::<Status>() == 16);
    assert!(std::mem::offset_of!(Status, completed) == 4);
    assert!(std::mem::offset_of!(Status, result) == 12);
};

pub struct Stream {
    dsp: *mut Dsp,
    offload: bool,
    computed: bool,
    lane: Arc<StreamLane>,
}

struct StreamLane {
    frames: u32,
    channels: u32,
    last: Mutex<u32>,
    convolver: Mutex<Option<convolve::Convolver>>,
    status: Box<Status>,
    jobs: offload::Jobs<Block>,
}

struct Block {
    ticket: u32,
    input: Option<Box<[f32]>>,
    output: usize,
    gains: [f32; 2],
}

#[repr(C)]
pub struct Command {
    gains: [f32; 2],
    input: *const f32,
    output: *mut f32,
    reserved: u64,
}

pub extern "system" fn XDspConnectWithMaximumStreamLimit(
    base: *mut c_void,
    base_length: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    out: *mut *mut Dsp,
) -> HRESULT {
    if base.is_null()
        || !(0x1_0000..=0x1F40_0000).contains(&base_length)
        || ir_seconds > 0x80
        || max_streams > 0x100
        || max_channels > 2
    {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    super::health::start();
    tracing::info!(
        base_length,
        ir_seconds,
        max_streams,
        max_channels,
        gain = gain(),
        "audio DSP: connected; reverb, TVs and phone calls are computed"
    );
    super::resident::track(
        base.cast(),
        base_length as usize,
        super::resident::Kind::Dsp,
    );
    let dsp = Box::new(Dsp {
        max_streams,
        active: Mutex::new(0),
        base: base as usize,
    });
    unsafe { out.write(Box::into_raw(dsp)) };
    S_OK
}

pub extern "system" fn XDspDisconnect(dsp: *mut Dsp) -> HRESULT {
    if dsp.is_null() {
        return E_INVALIDARG;
    }
    let dsp = unsafe { Box::from_raw(dsp) };
    super::resident::untrack(dsp.base as *const u8);
    drop(dsp);
    S_OK
}

fn valid(desc: &StreamDesc) -> bool {
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let shape = if kind == KIND_CONVOLUTION {
        (1..=2).contains(&channels)
            && matches!(frames, 0x200 | 0x400)
            && options & NO_CONVOLUTION_OPTION == 0
    } else {
        channels == 1 && matches!(frames, 0x200 | 0x400 | 0x800)
    };
    shape && (options & STEREO_ONLY_OPTIONS == 0 || channels == 2)
}

pub extern "system" fn XDspActivate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
) -> HRESULT {
    activate(dsp, desc, status, stream, offload_on())
}

fn activate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
    offload: bool,
) -> HRESULT {
    if status.is_null() || stream.is_null() {
        return E_POINTER;
    }
    if dsp.is_null() || desc.is_null() {
        return E_INVALIDARG;
    }
    let desc = unsafe { &*desc };
    if !valid(desc) {
        return E_INVALIDARG;
    }
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let (ir, ir_floats) = (desc.ir, desc.ir_floats);
    {
        let dsp = unsafe { &*dsp };
        let mut active = dsp.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= dsp.max_streams {
            return E_OUTOFMEMORY;
        }
        *active += 1;
    }
    let convolver = (kind == KIND_CONVOLUTION && channels == 1 && frames == 0x400 && !ir.is_null())
        .then(|| {
            convolve::Convolver::new(unsafe { std::slice::from_raw_parts(ir, ir_floats as usize) })
        })
        .flatten();
    tracing::debug!(
        kind,
        options,
        frames,
        channels,
        ir_floats,
        response_blocks = convolver.as_ref().map(convolve::Convolver::parts),
        "audio DSP stream: activated"
    );
    let computed = convolver.is_some();
    if computed {
        COMPUTED_STREAMS.fetch_add(1, Ordering::Relaxed);
    }
    let new = Box::new(Stream {
        dsp,
        offload: computed && offload,
        computed,
        lane: Arc::new(StreamLane {
            frames,
            channels,
            last: Mutex::new(0),
            convolver: Mutex::new(convolver),
            status: Box::new(Status {
                submitted: AtomicU32::new(0),
                completed: AtomicU32::new(0),
                reserved: AtomicU32::new(0),
                result: AtomicI32::new(S_OK),
            }),
            jobs: offload::Jobs::default(),
        }),
    });
    let status_block = std::ptr::from_ref::<Status>(&new.lane.status);
    let raw = Box::into_raw(new);
    unsafe {
        status.write(status_block);
        stream.write(raw);
    }
    S_OK
}

pub extern "system" fn XDspDeactivate(stream: *mut Stream) -> HRESULT {
    if stream.is_null() {
        return E_INVALIDARG;
    }
    let stream = unsafe { Box::from_raw(stream) };
    stream
        .lane
        .jobs
        .wait_below(0, "a DSP stream's deactivation");
    if stream.computed {
        COMPUTED_STREAMS.fetch_sub(1, Ordering::Relaxed);
    }
    let dsp = unsafe { &*stream.dsp };
    *dsp.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
    S_OK
}

fn ramp(output: &mut [f32], frames: u32, channels: u32, [begin, end]: [f32; 2]) {
    if (begin, end) == (1.0, 1.0) || frames == 0 {
        return;
    }
    let step = (end - begin) / frames as f32;
    let channels = channels.max(1) as usize;
    for (i, frame) in output.chunks_mut(channels).enumerate() {
        let scale = begin + i as f32 * step;
        frame.iter_mut().for_each(|s| *s *= scale);
    }
}

pub extern "system" fn XDspSubmitCommand(
    stream: *mut Stream,
    command: *const Command,
    ticket: *mut u32,
) -> HRESULT {
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    let (stream, command) = unsafe { (&*stream, &*command) };
    super::realtime_host::note_caller(super::realtime_host::Caller::DspBlock);
    let lane = &stream.lane;
    let mut last = lane.last.lock().unwrap_or_else(|e| e.into_inner());
    let next = last.wrapping_add(1);
    *last = next;
    lane.status.submitted.store(next, Ordering::Release);
    let samples = (lane.frames * lane.channels) as usize;
    if stream.offload {
        if lane.status.completed.load(Ordering::Acquire) != next.wrapping_sub(1) {
            LATE.fetch_add(1, Ordering::Relaxed);
        }
        if lane.jobs.wait_below(IN_FLIGHT_MOST, "a DSP submit") {
            WAITED.fetch_add(1, Ordering::Relaxed);
        }
        let input = (!command.input.is_null())
            .then(|| unsafe { std::slice::from_raw_parts(command.input, samples) }.into());
        if lane.jobs.push(Block {
            ticket: next,
            input,
            output: command.output as usize,
            gains: command.gains,
        }) {
            POOL.schedule(lane.clone());
        }
    } else {
        let input = (!command.input.is_null())
            .then(|| unsafe { std::slice::from_raw_parts(command.input, samples) });
        lane.compute(input, command.output, command.gains);
        lane.publish(next);
    }
    drop(last);
    if !ticket.is_null() {
        unsafe { ticket.write(next) };
    }
    S_OK
}

impl StreamLane {
    fn compute(&self, input: Option<&[f32]>, output: *mut f32, gains: [f32; 2]) {
        if output.is_null() {
            return;
        }
        let samples = (self.frames * self.channels) as usize;
        let mut convolver = self.convolver.lock().unwrap_or_else(|e| e.into_inner());
        match (convolver.as_mut(), input) {
            (Some(convolver), Some(input)) => {
                let output = unsafe { std::slice::from_raw_parts_mut(output, samples) };
                let start = Instant::now();
                convolver.process(input, output, gain());
                ramp(output, self.frames, self.channels, gains);
                let nanos = start.elapsed().as_nanos() as u64;
                BLOCKS.fetch_add(1, Ordering::Relaxed);
                NANOS.fetch_add(nanos, Ordering::Relaxed);
                WORST_NANOS.fetch_max(nanos, Ordering::Relaxed);
            }
            _ => unsafe { std::ptr::write_bytes(output, 0, samples) },
        }
    }

    fn publish(&self, ticket: u32) {
        self.status.result.store(S_OK, Ordering::Relaxed);
        self.status.completed.store(ticket, Ordering::Release);
    }
}

impl offload::Lane for StreamLane {
    fn run_one(&self) -> bool {
        if let Some(block) = self.jobs.pop() {
            OFFLOADED.fetch_add(1, Ordering::Relaxed);
            let output = block.output as *mut f32;
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.compute(block.input.as_deref(), output, block.gains);
            }));
            if ran.is_err() && !output.is_null() {
                tracing::error!("audio DSP: a block panicked on its thread; it goes out silent");
                unsafe { std::ptr::write_bytes(output, 0, (self.frames * self.channels) as usize) };
            }
            self.publish(block.ticket);
        }
        self.jobs.finish()
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dsp",
        dlls: &["chad.dll"],
        exports: vec![
            hle_export!(XDspConnectWithMaximumStreamLimit),
            hle_export!(XDspDisconnect),
            hle_export!(XDspActivate),
            hle_export!(XDspDeactivate),
            hle_export!(XDspSubmitCommand),
        ],
    }
}
