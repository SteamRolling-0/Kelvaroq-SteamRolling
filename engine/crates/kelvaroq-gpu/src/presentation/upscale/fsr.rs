// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::presentation::upscale::ffx::{self, Header};
use crate::device::object::This;

#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: Option<Message>,
}

#[repr(C)]
struct UpscaleVersion {
    header: Header,
    version: u32,
}

type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct DispatchUpscale {
    header: Header,
    pub(super) command_list: *mut c_void,
    pub(super) resources: [ffx::Resource; 7],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    pub(super) render: [u32; 2],
    pub(super) upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    pub(super) reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<ffx::Resource>() == 0x30);
    assert!(std::mem::size_of::<CreateUpscale>() == 0x30);
    assert!(std::mem::offset_of!(DispatchUpscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(DispatchUpscale, sharpness) == 0x18C);
    assert!(std::mem::offset_of!(DispatchUpscale, reset) == 0x198);
    assert!(std::mem::size_of::<DispatchUpscale>() == 0x1B0);
};

pub(super) const OUTPUT_SLOT: usize = 6;
const INPUT_SLOTS: [usize; 3] = [0, 1, 2];

const DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const MV_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;

static PREPARE_OUTCOME: OnceLock<Result<String, String>> = OnceLock::new();

pub fn prepare() -> Result<String, String> {
    PREPARE_OUTCOME
        .get_or_init(|| {
            let line = ffx::prepare()?;
            if ffx::versions(ffx::CREATE_UPSCALE).is_empty() {
                return Err(format!("the FidelityFX runtime offers no upscaler on this device ({line})"));
            }
            super::regeneration::prepare();
            Ok(line)
        })
        .clone()
}

pub fn ready() -> bool {
    PREPARE_OUTCOME.get().is_some_and(Result::is_ok)
}

static LAST_PROVIDER: Mutex<Option<ffx::Offered>> = Mutex::new(None);

pub fn served() -> Option<ffx::Served> {
    let running = LAST_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match running {
        Some(offered) => Some(offered.served(true)),
        None if ready() => ffx::selection(ffx::CREATE_UPSCALE).map(|offered| offered.served(false)),
        None => None,
    }
}

pub fn version() -> Option<String> {
    served().map(|s| s.version)
}

pub fn fsr4() -> ffx::Fsr4 {
    static OFFERED: OnceLock<Vec<ffx::Offered>> = OnceLock::new();
    if OFFERED.get().is_none() && ffx::api().is_some() {
        let asked = ffx::versions(ffx::CREATE_UPSCALE);
        if !asked.is_empty() {
            let _ = OFFERED.set(asked);
        }
    }
    let running = LAST_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    ffx::fsr4(OFFERED.get().map(Vec::as_slice).unwrap_or_default(), running.as_ref())
}

struct SharedContext {
    context: Mutex<Live>,
}

struct Live {
    handle: ffx::Context,
    regeneration: Option<super::regeneration::Stage>,
}

unsafe impl Send for SharedContext {}
unsafe impl Sync for SharedContext {}

impl Drop for SharedContext {
    fn drop(&mut self) {
        let Some(api) = ffx::api() else { return };
        let context = self.context.get_mut().unwrap_or_else(|e| e.into_inner());
        let result = unsafe { (api.destroy)(&mut context.handle, std::ptr::null()) };
        if result != ffx::OK {
            tracing::warn!(result, "FSR: a context could not be destroyed");
        }
        CONTEXTS_DROPPED.fetch_add(1, Relaxed);
    }
}

pub(crate) struct Context {
    runtime: Option<Arc<SharedContext>>,
}

static CONTEXTS_MADE: AtomicU64 = AtomicU64::new(0);
static CONTEXTS_DROPPED: AtomicU64 = AtomicU64::new(0);
static CONTEXTS_REFUSED: AtomicU64 = AtomicU64::new(0);
static DISPATCHES_DONE: AtomicU64 = AtomicU64::new(0);
static DISPATCHES_FAILED: AtomicU64 = AtomicU64::new(0);
static DISPATCHES_EMPTY: AtomicU64 = AtomicU64::new(0);

pub(crate) fn contexts_alive() -> u64 {
    CONTEXTS_MADE.load(Relaxed).saturating_sub(CONTEXTS_DROPPED.load(Relaxed))
}

pub(crate) fn evaluated() -> u64 {
    DISPATCHES_DONE.load(Relaxed)
}

unsafe extern "C" fn log_runtime_message(kind: u32, text: *const u16) {
    static MESSAGES_LOGGED: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || MESSAGES_LOGGED.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let mut len = 0;
    while unsafe { text.add(len).read() } != 0 {
        len += 1;
    }
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    let kind = if kind == 0 { "error" } else { "warning" };
    tracing::warn!(kind, "FSR: the runtime says: {}", text.trim_end());
}

fn read_header_version(desc: *const u8) -> Option<u32> {
    let mut next = unsafe { desc.cast::<Header>().read_unaligned() }.next;
    for _ in 0..8 {
        if next.is_null() {
            return None;
        }
        let header = unsafe { next.read_unaligned() };
        if header.kind == ffx::CREATE_UPSCALE_VERSION {
            return Some(unsafe { next.cast::<UpscaleVersion>().read_unaligned() }.version);
        }
        next = header.next;
    }
    None
}

pub(crate) fn create(desc: *const u8) -> (Context, u32) {
    let _zone = kelvaroq_tracy::zone!("upscaler: FSR context");
    let title = unsafe { desc.cast::<CreateUpscale>().read_unaligned() };
    let refused = |why: &str, result: u32| {
        CONTEXTS_REFUSED.fetch_add(1, Relaxed);
        tracing::error!(result, "FSR: the title's upscaler context was not made: {why}");
        (Context { runtime: None }, if result == ffx::OK { ffx::ERROR } else { result })
    };
    let Some(api) = ffx::api() else { return refused("no FidelityFX runtime", ffx::ERROR) };
    let Some(mut backend) = ffx::backend() else { return refused("no host device", ffx::ERROR) };
    let version = read_header_version(desc);
    let mut version_desc = UpscaleVersion { header: Header::new(ffx::CREATE_UPSCALE_VERSION), version: version.unwrap_or(0) };
    if version.is_some() {
        backend.header.next = &mut version_desc.header;
    }
    let mut create = CreateUpscale {
        header: Header { kind: ffx::CREATE_UPSCALE, next: &mut backend.header },
        flags: title.flags,
        max_render: title.max_render,
        max_upscale: title.max_upscale,
        message: Some(log_runtime_message as Message),
    };
    let mut context: ffx::Context = std::ptr::null_mut();
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the FSR context is made");
    let result = unsafe { (api.create)(&mut context, &mut create.header, std::ptr::null()) };
    memory("right after the FSR context is made");
    if result != ffx::OK || context.is_null() {
        return refused("the runtime refused it", result);
    }
    CONTEXTS_MADE.fetch_add(1, Relaxed);
    let running = ffx::provider(&mut context);
    tracing::info!(
        flags = format_args!("{:#x}", title.flags),
        max_render = format_args!("{}x{}", title.max_render[0], title.max_render[1]),
        max_upscale = format_args!("{}x{}", title.max_upscale[0], title.max_upscale[1]),
        headers = version.map_or("none".to_owned(), |v| format!("{}.{}.{}", v >> 22, (v >> 12) & 0x3FF, v & 0xFFF)),
        runs = running.as_ref().map_or_else(|| "?".to_owned(), ffx::Offered::label),
        from_driver = running.as_ref().is_some_and(ffx::Offered::from_driver),
        "FSR: the title's upscaler context made"
    );
    *LAST_PROVIDER.lock().unwrap_or_else(|e| e.into_inner()) = running;
    let live = Live { handle: context, regeneration: Default::default() };
    (Context { runtime: Some(Arc::new(SharedContext { context: Mutex::new(live) })) }, ffx::OK)
}

pub(crate) fn query(ctx: &Context, desc: *mut u8) -> Option<u32> {
    let runtime = ctx.runtime.as_ref()?;
    let api = ffx::api()?;
    let kind = unsafe { desc.cast::<Header>().read_unaligned() }.kind;
    let size = match kind {
        ffx::QUERY_UPSCALE_JITTER_PHASE_COUNT => 0x20,
        ffx::QUERY_UPSCALE_JITTER_OFFSET => 0x28,
        ffx::QUERY_UPSCALE_GPU_MEMORY => 0x18,
        _ => return None,
    };
    let mut copy = [0u64; 5];
    unsafe { std::ptr::copy_nonoverlapping(desc.cast_const(), copy.as_mut_ptr().cast::<u8>(), size) };
    copy[1] = 0;
    let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
    Some(unsafe { (api.query)(&mut context.handle, copy.as_mut_ptr().cast()) })
}

fn to_legacy_state(state: u32) -> u32 {
    const MAP: [(u32, u32); 9] = [
        (ffx::STATE_UNORDERED_ACCESS, 0x8),
        (ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),
        (1 << 4, 0x800),
        (1 << 5, 0x400),
        (1 << 6, 0x200),
        (1 << 8, 0x4),
        (1 << 9, 0x10),
        (1 << 0, 0),
    ];
    MAP.iter().filter(|(bit, _)| state & bit != 0).fold(0, |s, (_, legacy)| s | legacy)
}

fn count_failure(what: &str, result: u32) {
    DISPATCHES_FAILED.fetch_add(1, Relaxed);
    static FAILURE_LOGGED: AtomicBool = AtomicBool::new(false);
    if !FAILURE_LOGGED.swap(true, Relaxed) {
        tracing::error!(
            what,
            result,
            "FSR: a call failed (said once; counted)"
        );
    }
}

pub(crate) fn dispatch(ctx: &Context, ctx_flags: u32, desc: *const u8, title_list: This) -> u32 {
    let _zone = kelvaroq_tracy::zone!("upscaler: FSR dispatch");
    let title = unsafe { desc.cast::<DispatchUpscale>().read_unaligned() };
    let Some(api) = ffx::api() else { return ffx::ERROR };
    let Some(runtime) = ctx.runtime.clone() else {
        DISPATCHES_EMPTY.fetch_add(1, Relaxed);
        return ffx::ERROR;
    };
    let mut code = ffx::ERROR;
    let mut ran = false;
    crate::submission::list::with_state(title_list, |list, state| {
        ran = true;
        let _external = list.list.external_section();
        let named = title.resources.map(|r| r.resource as This);
        let needs = |i: usize| if i == OUTPUT_SLOT { ffx::STATE_UNORDERED_ACCESS } else { ffx::STATE_COMPUTE_READ };
        let moved: Vec<(usize, u32, u32)> = (0..7)
            .filter(|&i| !named[i].is_null() && crate::textures::resource::host_side(named[i]).is_some())
            .filter(|&i| title.resources[i].state & needs(i) == 0)
            .map(|i| (i, to_legacy_state(title.resources[i].state), to_legacy_state(needs(i))))
            .collect();
        for &(i, from, to) in &moved {
            crate::submission::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        }
        let host: Vec<_> = (0..7)
            .map(|i| match i {
                OUTPUT_SLOT => crate::presentation::upscale::dlss::output_resource(list, named[i]),
                _ => crate::presentation::upscale::dlss::input_resource(list, named[i]),
            })
            .collect();
        let missing: Vec<usize> = INPUT_SLOTS.into_iter().chain([OUTPUT_SLOT]).filter(|&i| host[i].is_none()).collect();
        let mut result = None;
        if missing.is_empty() {
            crate::diag::card_time::own(list, "layer: FSR upscaling");
            let marker = crate::diag::gpu_markers::enter_in(list, "FSR upscaling");
            let mut d = title;
            d.header.next = std::ptr::null_mut();
            d.command_list = list.list.as_raw();
            for (i, resource) in d.resources.iter_mut().enumerate() {
                let stated = if moved.iter().any(|m| m.0 == i) { needs(i) } else { title.resources[i].state };
                *resource = match host[i] {
                    Some(h) => ffx::resource(h, stated),
                    None => ffx::Resource::NONE,
                };
            }
            let sharpness = crate::presentation::upscale::sharpen::strength();
            d.sharpen = u8::from(sharpness > 0.0);
            d.sharpness = sharpness;
            let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
            let Live { handle, regeneration } = &mut *context;
            let mut stage =
                super::regeneration::Stage::select(regeneration, super::regeneration::watching());
            let mut applied = false;
            if let Some(stage) = stage.as_deref_mut()
                && title.vectors_scale == [1.0; 2]
                && title.pre_exposure == 1.0
                && title.flags == 0 && title.reset <= 1
                && named[3..6].iter().all(|slot| slot.is_null())
            {
                let inputs = super::regeneration::Inputs {
                    textures: INPUT_SLOTS.map(|i| host[i].expect("resolved FSR input")),
                    dispatch: super::rr::Dispatch {
                        depth: named[1], render: title.render, output: title.upscale,
                        planes: title.planes, fov: title.fov,
                        depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                        hdr: ctx_flags & super::dlss::FFX_HDR != 0, running: false,
                    },
                    flags: ctx_flags, reset: title.reset != 0, jitter: title.jitter,
                };
                if let Some(filtered) = stage.record(list, state, inputs) {
                    d.resources[0] = filtered;
                    applied = true;
                }
            } else if let Some(stage) = stage.as_deref_mut() {
                stage.skip();
            }
            result = Some(unsafe { (api.dispatch)(handle, &d.header) });
            if let Some(stage) = stage {
                stage.complete(result == Some(ffx::OK), applied);
            }
            crate::diag::gpu_markers::exit_in(list, marker);
        } else {
            DISPATCHES_EMPTY.fetch_add(1, Relaxed);
            static MISSING_LOGGED: AtomicBool = AtomicBool::new(false);
            if !MISSING_LOGGED.swap(true, Relaxed) {
                tracing::warn!(
                    missing = ?missing,
                    "FSR: a dispatch recorded nothing; a resource the title named (by its place: colour 0, depth 1, \
                     motion vectors 2, output 6) has no host copy (said once; counted)"
                );
            }
        }
        for &(i, from, to) in &moved {
            crate::submission::barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }
        let Some(result) = result else { return };
        state.after_foreign(list);
        list.hold(Box::new(runtime.clone()));
        if result != ffx::OK {
            count_failure("dispatching", result);
            return;
        }
        DISPATCHES_DONE.fetch_add(1, Relaxed);
        code = ffx::OK;
        crate::memory::copy_back::origin::dispatched(list.id(), named[0], named[OUTPUT_SLOT]);
        crate::presentation::framegen::dlssfg::dispatched(
            list,
            title_list,
            &crate::presentation::framegen::dlssfg::Dispatched {
                depth: named[1],
                vectors: named[2],
                render: title.render,
                upscale: title.upscale,
                vectors_scale: title.vectors_scale,
                jitter: title.jitter,
                reset: title.reset != 0,
                planes: title.planes,
                fov: title.fov,
                depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                vectors_jittered: ctx_flags & MV_JITTERED != 0,
                vectors_at_output: ctx_flags & DISPLAY_RESOLUTION_MV != 0,
            },
        );
    });
    if !ran {
        DISPATCHES_EMPTY.fetch_add(1, Relaxed);
    }
    code
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "FSR {:.2} dispatched, {:.2} failed, {:.2} with nothing recorded (no host list, resource or context); since \
         the start {} contexts made, {} destroyed, {} refused",
        per(&DISPATCHES_DONE),
        per(&DISPATCHES_FAILED),
        per(&DISPATCHES_EMPTY),
        CONTEXTS_MADE.load(Relaxed),
        CONTEXTS_DROPPED.load(Relaxed),
        CONTEXTS_REFUSED.load(Relaxed),
    )
}
