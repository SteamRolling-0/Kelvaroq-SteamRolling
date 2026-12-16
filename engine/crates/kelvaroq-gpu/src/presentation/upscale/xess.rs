// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::device::object::This;

mod runtime;

use crate::presentation::upscale::dlss::{
    FFX_AUTO_EXPOSURE, FFX_DEPTH_INVERTED, FFX_DISPLAY_RESOLUTION_MV, FFX_HDR, FFX_MV_JITTERED,
};
use runtime::{
    Api, ENABLE_AUTOEXPOSURE, EXPOSURE_SCALE_TEXTURE, ExecuteParams, HIGH_RES_MV, Handle,
    INVERTED_DEPTH, InitParams, JITTERED_MV, LDR_INPUT_COLOR, LIBRARY, LOG_WARNING, PRESETS, Size,
    Version, WIDEST, library_path, load, result_words, succeeded, version_text,
};

static API: OnceLock<Api> = OnceLock::new();
static PREPARED: OnceLock<Result<String, String>> = OnceLock::new();
static VERSION: OnceLock<Option<String>> = OnceLock::new();

static LOCK: Mutex<()> = Mutex::new(());

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub const LEAST_SCALE: f32 = 0.334;

pub fn prepare() -> Result<String, String> {
    PREPARED
        .get_or_init(|| {
            let host = crate::host::host().ok_or("no host D3D12 device")?;
            let beside = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("xess")))
                .filter(|dir| dir.join(LIBRARY).is_file());
            let path = library_path(std::env::var("KELVAROQ_XESS_PATH").ok().as_deref(), beside)?;
            let api = load(&path)?;
            let mut raw = Version::default();
            unsafe { (api.get_version)(&mut raw) };
            let version = version_text(raw);
            let began = std::time::Instant::now();
            let mut handle: Handle = std::ptr::null_mut();
            let made = crate::diag::start_memory::watch(
                crate::diag::start_memory::Made::Own,
                || "XeSS's probe context".to_owned(),
                || unsafe { (api.create)(host.device.as_raw(), &mut handle) },
            );
            let runtime = format!(
                "libxess {} at {}",
                version.as_deref().unwrap_or("?"),
                path.display()
            );
            if !succeeded(made) || handle.is_null() {
                return Err(format!("{} ({made}; {runtime})", result_words(made)));
            }
            let driver = unsafe {
                let driver = (api.optimal_driver)(handle);
                (api.destroy)(handle);
                driver
            };
            let _ = VERSION.set(version);
            let _ = API.set(api);
            Ok(format!(
                "{runtime}; the card accepted ({:.0} ms){}",
                began.elapsed().as_secs_f64() * 1e3,
                if driver == 2 {
                    "; the driver is older than XeSS wants: quality or speed may suffer"
                } else {
                    ""
                }
            ))
        })
        .clone()
}

pub(crate) fn folder() -> Result<std::path::PathBuf, String> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("xess")))
        .filter(|dir| dir.is_dir());
    let path = library_path(std::env::var("KELVAROQ_XESS_PATH").ok().as_deref(), beside)?;
    Ok(path.parent().map(std::path::Path::to_path_buf).unwrap_or_default())
}

pub fn ready() -> bool {
    PREPARED.get().is_some_and(Result::is_ok)
}

pub fn unavailable() -> Option<&'static str> {
    match PREPARED.get() {
        Some(Ok(_)) => None,
        Some(Err(why)) => Some(why),
        None => Some("XeSS was not readied in this run"),
    }
}

pub fn version() -> Option<String> {
    VERSION.get().cloned().flatten()
}

unsafe extern "C" fn log_message(message: *const std::ffi::c_char, level: i32) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if message.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy();
    let kind = if level >= 3 { "error" } else { "warning" };
    tracing::warn!(kind, "XeSS: the runtime says: {}", text.trim_end());
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Inputs {
    pub title_list: This,
    pub color: This,
    pub depth: This,
    pub vectors: This,
    pub exposure: This,
    pub output: This,
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub pre_exposure: f32,
    pub reset: bool,
    pub planes: [f32; 2],
    pub fov: f32,
}

impl Inputs {
    pub(crate) fn read(desc: *const u8) -> Self {
        fn at<T: Copy>(desc: *const u8, offset: usize) -> T {
            unsafe { desc.add(offset).cast::<T>().read_unaligned() }
        }
        let resource = |offset| at::<usize>(desc, offset) as This;
        Inputs {
            title_list: resource(0x10),
            color: resource(0x18),
            depth: resource(0x48),
            vectors: resource(0x78),
            exposure: resource(0xA8),
            output: resource(0x138),
            jitter: [at(desc, 0x168), at(desc, 0x16C)],
            vectors_scale: [at(desc, 0x170), at(desc, 0x174)],
            render: [at(desc, 0x178), at(desc, 0x17C)],
            upscale: [at(desc, 0x180), at(desc, 0x184)],
            pre_exposure: at(desc, 0x194),
            reset: at::<u8>(desc, 0x198) != 0,
            planes: [at(desc, 0x19C), at(desc, 0x1A0)],
            fov: at(desc, 0x1A4),
        }
    }
}

fn init_flags(ffx: u32, auto_exposure: bool) -> u32 {
    let mut flags = if auto_exposure {
        ENABLE_AUTOEXPOSURE
    } else {
        EXPOSURE_SCALE_TEXTURE
    };
    for (from, to) in [
        (FFX_DISPLAY_RESOLUTION_MV, HIGH_RES_MV),
        (FFX_DEPTH_INVERTED, INVERTED_DEPTH),
        (FFX_MV_JITTERED, JITTERED_MV),
    ] {
        if ffx & from != 0 {
            flags |= to;
        }
    }
    if ffx & FFX_HDR == 0 {
        flags |= LDR_INPUT_COLOR;
    }
    flags
}

fn velocity_scale(scale: [f32; 2]) -> [f32; 2] {
    scale.map(|v| if v == 0.0 { 1.0 } else { v })
}

fn first_reset_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = first_reset_by(std::env::var("KELVAROQ_XESS_FIRST_RESET").ok().as_deref());
        tracing::info!(
            on,
            "XeSS: a new context's first execution resets its history (KELVAROQ_XESS_FIRST_RESET)"
        );
        on
    })
}

fn first_reset_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn history_reset(asked: bool, fresh: bool, on: bool) -> bool {
    asked || (fresh && on)
}

fn exposure_multiplier(pre_exposure: f32) -> f32 {
    if pre_exposure.is_finite() && pre_exposure > 0.0 {
        1.0 / pre_exposure
    } else {
        1.0
    }
}

fn preset_from(render: [u32; 2], output: [u32; 2]) -> usize {
    let reaches = |most: f32| (0..2).all(|i| (render[i] as f32 + 1.0) * most >= output[i] as f32);
    PRESETS
        .iter()
        .position(|&(_, most, _)| reaches(most))
        .unwrap_or(WIDEST)
}

fn execute_params(inputs: &Inputs, resources: [*mut c_void; 5]) -> ExecuteParams {
    let [color, velocity, depth, exposure_scale_texture, output] = resources;
    ExecuteParams {
        color,
        velocity,
        depth,
        exposure_scale_texture,
        responsive_mask: std::ptr::null_mut(),
        output,
        jitter: inputs.jitter,
        exposure_scale: 1.0,
        reset_history: u32::from(inputs.reset),
        input: Size {
            x: inputs.render[0],
            y: inputs.render[1],
        },
        color_base: Size::default(),
        velocity_base: Size::default(),
        depth_base: Size::default(),
        responsive_mask_base: Size::default(),
        reserved: Size::default(),
        output_base: Size::default(),
        descriptor_heap: std::ptr::null_mut(),
        descriptor_heap_offset: 0,
    }
}

struct Made {
    handle: usize,
    output: [u32; 2],
    flags: u32,
    range: [Size; 2],
    fresh: AtomicBool,
}

unsafe impl Send for Made {}
unsafe impl Sync for Made {}

impl Made {
    fn serves(&self, output: [u32; 2], flags: u32, render: [u32; 2]) -> bool {
        let exposure = ENABLE_AUTOEXPOSURE | EXPOSURE_SCALE_TEXTURE;
        self.output == output
            && self.flags & !exposure == flags & !exposure
            && (self.flags & ENABLE_AUTOEXPOSURE != 0 || flags & ENABLE_AUTOEXPOSURE == 0)
            && self.holds(render)
    }

    fn holds(&self, render: [u32; 2]) -> bool {
        holds(self.range, render)
    }
}

fn holds([least, most]: [Size; 2], [w, h]: [u32; 2]) -> bool {
    (least.x..=most.x).contains(&w) && (least.y..=most.y).contains(&h)
}

struct Refusal {
    output: [u32; 2],
    flags: u32,
    retry: Vec<[Size; 2]>,
}

impl Refusal {
    fn blocks(&self, output: [u32; 2], flags: u32, render: [u32; 2]) -> bool {
        self.output == output
            && self.flags == flags
            && !self.retry.iter().any(|&r| holds(r, render))
    }

    fn select(
        &mut self,
        first: usize,
        render: [u32; 2],
        recover: bool,
        mut query: impl FnMut(usize) -> Option<[Size; 2]>,
    ) -> Option<(usize, [Size; 2])> {
        let end = if recover { first } else { 0 };
        for i in (first..PRESETS.len()).chain(0..end) {
            let Some(range) = query(i) else { continue };
            if holds(range, render) {
                self.retry.clear();
                return Some((i, range));
            }
            if recover {
                self.retry.push(range);
            }
        }
        None
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let Some(api) = API.get() else { return };
        let _held = lock();
        let result = unsafe { (api.destroy)(self.handle as Handle) };
        if !succeeded(result) {
            tracing::warn!(result, "XeSS: a context could not be destroyed");
        }
        DROPPED.fetch_add(1, Relaxed);
    }
}

fn make(api: &Api, request: &mut Refusal, render: [u32; 2], first: usize) -> Result<Made, String> {
    let (output, flags) = (request.output, request.flags);
    let _zone = kelvaroq_tracy::zone!("upscaler: make the XeSS context");
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let _held = lock();
    let mut handle: Handle = std::ptr::null_mut();
    let result = unsafe { (api.create)(host.device.as_raw(), &mut handle) };
    if !succeeded(result) || handle.is_null() {
        return Err(format!("no context: {} ({result})", result_words(result)));
    }
    let destroyed = |why: String| -> Result<Made, String> {
        unsafe { (api.destroy)(handle) };
        Err(why)
    };
    unsafe { (api.logging)(handle, LOG_WARNING, log_message) };
    let size = Size {
        x: output[0],
        y: output[1],
    };
    let fits = |preset: usize| {
        let (mut optimal, mut least, mut most) =
            (Size::default(), Size::default(), Size::default());
        let result = unsafe {
            (api.optimal)(
                handle,
                &size,
                PRESETS[preset].0,
                &mut optimal,
                &mut least,
                &mut most,
            )
        };
        succeeded(result).then_some([least, most])
    };
    let Some((preset, range)) = request.select(first, render, super::recovery::enabled(), fits)
    else {
        return destroyed(format!(
            "no preset takes a render of {}x{} to {}x{}",
            render[0], render[1], output[0], output[1]
        ));
    };
    let params = InitParams {
        output: size,
        quality: PRESETS[preset].0,
        flags,
        creation_node_mask: 1,
        visible_node_mask: 1,
        buffer_heap: std::ptr::null_mut(),
        buffer_heap_offset: 0,
        texture_heap: std::ptr::null_mut(),
        texture_heap_offset: 0,
        pipeline_library: std::ptr::null_mut(),
    };
    host.log_video_memory("right before the XeSS context is initialised");
    let began = std::time::Instant::now();
    let result = unsafe { (api.init)(handle, &params) };
    let init_ms = began.elapsed().as_secs_f64() * 1e3;
    host.log_video_memory("right after the XeSS context is initialised");
    if !succeeded(result) {
        return destroyed(format!(
            "not initialised: {} ({result})",
            result_words(result)
        ));
    }
    let mut xefx = Version::default();
    unsafe { (api.xefx_version)(handle, &mut xefx) };
    MADE.fetch_add(1, Relaxed);
    tracing::info!(
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        preset = PRESETS[preset].2,
        takes = format_args!(
            "{}x{} to {}x{}",
            range[0].x, range[0].y, range[1].x, range[1].y
        ),
        flags = format_args!("{flags:#x}"),
        intel_xefx = version_text(xefx).as_deref().unwrap_or("none"),
        init_ms = format_args!("{init_ms:.0}"),
        "XeSS: context made"
    );
    Ok(Made {
        handle: handle as usize,
        output,
        flags,
        range,
        fresh: AtomicBool::new(true),
    })
}

pub(crate) struct Context {
    made: Mutex<Option<Arc<Made>>>,
    refused: Mutex<Option<Refusal>>,
}

impl Context {
    pub(crate) fn new() -> Self {
        Context {
            made: Mutex::new(None),
            refused: Mutex::new(None),
        }
    }

    fn for_dispatch(
        &self,
        api: &Api,
        output: [u32; 2],
        flags: u32,
        render: [u32; 2],
    ) -> Option<Arc<Made>> {
        let mut slot = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(made) = slot.as_ref().filter(|m| m.serves(output, flags, render)) {
            return Some(made.clone());
        }
        let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        if refused
            .as_ref()
            .is_some_and(|r| r.blocks(output, flags, render))
        {
            return None;
        }
        let first = match slot.as_ref() {
            Some(m) if m.output == output && !m.holds(render) => WIDEST,
            _ => preset_from(render, output),
        };
        let mut request = Refusal {
            output,
            flags,
            retry: Vec::new(),
        };
        match make(api, &mut request, render, first) {
            Ok(made) => {
                *refused = None;
                let made = Arc::new(made);
                *slot = Some(made.clone());
                Some(made)
            }
            Err(why) => {
                *refused = Some(request);
                REFUSED.fetch_add(1, Relaxed);
                tracing::error!("XeSS: {why}; the runtime refused the context");
                None
            }
        }
    }
}

static MADE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static EMPTY: AtomicU64 = AtomicU64::new(0);

pub(crate) fn contexts_alive() -> u64 {
    MADE.load(Relaxed).saturating_sub(DROPPED.load(Relaxed))
}

pub(crate) fn evaluated() -> u64 {
    DONE.load(Relaxed)
}

pub(super) fn evaluate(
    guard: bool,
    velocity: i32,
    exposure: i32,
    execute: impl FnOnce() -> i32,
) -> Result<(), (&'static str, i32)> {
    if guard && !succeeded(velocity) {
        return Err(("velocity", velocity));
    }
    if guard && !succeeded(exposure) {
        return Err(("exposure", exposure));
    }
    let result = execute();
    if succeeded(result) {
        Ok(())
    } else {
        Err(("execute", result))
    }
}

pub(crate) fn dispatch(ctx: &Context, ctx_flags: u32, desc: *const u8) -> u32 {
    let _zone = kelvaroq_tracy::zone!("upscaler: XeSS dispatch");
    const FFX_OK: u32 = 0;
    const FFX_ERROR: u32 = 1;
    let Some(api) = API.get() else {
        return FFX_ERROR;
    };
    let inputs = Inputs::read(desc);
    let mut code = FFX_ERROR;
    let mut ran = false;
    crate::submission::list::with_state(inputs.title_list, |list, state| {
        use crate::presentation::upscale::dlss::{input_resource, output_resource};
        ran = true;
        let _external = list.list.external_section();
        let raw = |r: Option<&windows::Win32::Graphics::Direct3D12::ID3D12Resource>| {
            r.map(|r| r.as_raw())
        };
        let found = (
            input_resource(list, inputs.color),
            raw(input_resource(list, inputs.depth)),
            raw(input_resource(list, inputs.vectors)),
            output_resource(list, inputs.output),
        );
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            EMPTY.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "XeSS: a dispatch lacks a host resource (false; said once; counted)"
                );
            }
            return;
        };
        let exposure = raw(input_resource(list, inputs.exposure));
        let auto_exposure = ctx_flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none();
        let flags = init_flags(ctx_flags, auto_exposure);
        let Some(made) = ctx.for_dispatch(api, inputs.upscale, flags, inputs.render) else {
            EMPTY.fetch_add(1, Relaxed);
            return;
        };
        let texture = if made.flags & EXPOSURE_SCALE_TEXTURE != 0 {
            exposure.unwrap_or(std::ptr::null_mut())
        } else {
            std::ptr::null_mut()
        };
        let mut params = execute_params(
            &inputs,
            [color.as_raw(), vectors, depth, texture, out.as_raw()],
        );
        params.reset_history = u32::from(history_reset(
            inputs.reset,
            made.fresh.load(Relaxed),
            first_reset_on(),
        ));
        let [sx, sy] = velocity_scale(inputs.vectors_scale);
        crate::diag::card_time::own(list, "layer: XeSS upscaling");
        let marker = crate::diag::gpu_markers::enter_in(list, "XeSS upscaling");
        let result = {
            let _held = lock();
            let handle = made.handle as Handle;
            unsafe {
                evaluate(
                    super::recovery::enabled(),
                    (api.velocity_scale)(handle, sx, sy),
                    (api.exposure_multiplier)(handle, exposure_multiplier(inputs.pre_exposure)),
                    || (api.execute)(handle, list.list.as_raw(), &params),
                )
            }
        };
        if result.is_ok() {
            made.fresh.store(false, Relaxed);
        }
        state.after_foreign(list);
        crate::diag::gpu_markers::exit_in(list, marker);
        let output = made.output;
        list.hold(Box::new(made));
        if let Err((stage, result)) = result {
            FAILED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::error!(
                    stage,
                    result,
                    "XeSS: a dispatch failed ({}) (said once; counted)",
                    result_words(result)
                );
            }
            return;
        }
        DONE.fetch_add(1, Relaxed);
        code = FFX_OK;
        crate::diag::arc_rect::reconstructed(
            color,
            out,
            [params.input.x, params.input.y],
            output,
            [params.color_base.x, params.color_base.y],
            [params.output_base.x, params.output_base.y],
        );
        crate::presentation::upscale::sharpen::record(
            list,
            state,
            out.as_raw(),
            ctx_flags & FFX_HDR != 0,
            crate::presentation::upscale::dlss::XESS,
        );
        crate::presentation::framegen::dlssfg::dispatched(
            list,
            inputs.title_list,
            &crate::presentation::framegen::dlssfg::Dispatched {
                depth: inputs.depth,
                vectors: inputs.vectors,
                render: inputs.render,
                upscale: inputs.upscale,
                vectors_scale: inputs.vectors_scale,
                jitter: inputs.jitter,
                reset: inputs.reset,
                planes: inputs.planes,
                fov: inputs.fov,
                depth_inverted: ctx_flags & FFX_DEPTH_INVERTED != 0,
                vectors_jittered: ctx_flags & FFX_MV_JITTERED != 0,
                vectors_at_output: ctx_flags & FFX_DISPLAY_RESOLUTION_MV != 0,
            },
        );
    });
    if !ran {
        EMPTY.fetch_add(1, Relaxed);
    }
    code
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "XeSS {:.2} dispatched, {:.2} failed, {:.2} with nothing recorded; since the start {} contexts made, {} \
         destroyed, {} refused",
        per(&DONE),
        per(&FAILED),
        per(&EMPTY),
        MADE.load(Relaxed),
        DROPPED.load(Relaxed),
        REFUSED.load(Relaxed),
    )
}
