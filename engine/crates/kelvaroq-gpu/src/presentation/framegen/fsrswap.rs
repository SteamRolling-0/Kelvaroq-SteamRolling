// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod rules;

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12GraphicsCommandList};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain3, IDXGISwapChain4};
use windows::core::Interface;

use crate::presentation::framegen::{dlssfg, fsrfg, hudless};
use crate::presentation::upscale::ffx::{self, Header};

const CREATE_WRAP: u64 = 0x0003_0001;
const CREATE_WRAP_VERSION: u64 = 0x0003_000B;
const HEADERS_VERSION: u32 = 4 << 22;

#[repr(C)]
struct Wrap {
    header: Header,
    swap_chain: *mut *mut c_void,
    queue: *mut c_void,
}

#[repr(C)]
struct WrapVersion {
    header: Header,
    version: u32,
}

const _: () = {
    assert!(size_of::<Wrap>() == 32);
    assert!(size_of::<WrapVersion>() == 24);
};

const HELD_FRAMES: usize = 4;

pub(crate) fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| rules::switch_on(std::env::var("KELVAROQ_FSR_SWAPCHAIN").ok().as_deref()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Made {
    buffers: [u32; 2],
    format: i32,
    render: [u32; 2],
    flags: u32,
}

struct Route {
    proxy: IDXGISwapChain4,
    context: Option<(fsrfg::Context, Made)>,
    refused: Option<Made>,
    on: bool,
    held: VecDeque<Arc<dyn Any + Send + Sync>>,
    last: Option<Instant>,
}

unsafe impl Send for Route {}

static ROUTE: Mutex<Option<Route>> = Mutex::new(None);

static TAKEN: AtomicBool = AtomicBool::new(false);

static HANDED: AtomicU64 = AtomicU64::new(0);
static NOT_ASKED: AtomicU64 = AtomicU64::new(0);
static READ_NOW: AtomicU64 = AtomicU64::new(0);
static PLACED: AtomicU64 = AtomicU64::new(0);
static NO_FRAME: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn taken() -> bool {
    TAKEN.load(Relaxed)
}

pub(crate) fn on() -> bool {
    taken() && held(&ROUTE).as_ref().is_some_and(|r| r.on)
}

pub(crate) fn generates() -> bool {
    taken() && dlssfg::fsr_asked()
}

pub(crate) fn wrap(made: IDXGISwapChain3, queue: &ID3D12CommandQueue) -> IDXGISwapChain3 {
    if !asked() {
        return made;
    }
    match wrapped(&made, queue) {
        Ok((proxy, line)) => {
            tracing::info!("FSR frame generation on AMD's swap chain: {line}");
            proxy
        }
        Err(why) => {
            tracing::warn!(
                "FSR frame generation on AMD's swap chain not taken: {why}; the layer presents its own way"
            );
            made
        }
    }
}

fn wrapped(
    made: &IDXGISwapChain3,
    queue: &ID3D12CommandQueue,
) -> Result<(IDXGISwapChain3, String), String> {
    use crate::presentation::framegen::streamline;
    if streamline::handed() || streamline::live() {
        return Err("DLSS frame generation through Streamline holds the swap chain".to_owned());
    }
    ffx::prepare().map_err(|why| format!("no FidelityFX runtime ({why})"))?;
    let api = ffx::api().ok_or("no FidelityFX runtime")?;
    let offered = ffx::versions(CREATE_WRAP);
    let given: IDXGISwapChain4 = made
        .cast()
        .map_err(|e| format!("the swap chain is not an IDXGISwapChain4 ({e})"))?;
    let mut swap_chain = given.into_raw();
    let mut version = WrapVersion {
        header: Header::new(CREATE_WRAP_VERSION),
        version: HEADERS_VERSION,
    };
    let mut wrap = Wrap {
        header: Header {
            kind: CREATE_WRAP,
            next: &mut version.header,
        },
        swap_chain: &mut swap_chain,
        queue: queue.as_raw(),
    };
    let mut context: ffx::Context = std::ptr::null_mut();
    let result = unsafe { (api.create)(&mut context, &mut wrap.header, std::ptr::null()) };
    if result != ffx::OK || context.is_null() || swap_chain.is_null() {
        return Err(format!(
            "the runtime did not wrap the swap chain (FidelityFX {result})"
        ));
    }
    let proxy = unsafe { IDXGISwapChain4::from_raw(swap_chain) };
    let running = ffx::provider(&mut context).map_or_else(|| "?".to_owned(), |o| o.label());
    let names: Vec<&str> = offered.iter().map(|o| o.name.as_str()).collect();
    let names = if names.is_empty() {
        "none listed".to_owned()
    } else {
        names.join(", ")
    };
    let presenting = IDXGISwapChain3::clone(&proxy);
    *held(&ROUTE) = Some(Route {
        proxy,
        context: None,
        refused: None,
        on: false,
        held: VecDeque::new(),
        last: None,
    });
    TAKEN.store(true, Relaxed);
    Ok((
        presenting,
        format!(
            "the swap chain is AMD's proxy (KELVAROQ_FSR_SWAPCHAIN=1), version {running} (offered {names}); it generates and paces \
             FSR's frames, the layer's own presenting of them is off"
        ),
    ))
}

pub(crate) struct Shown {
    pub(crate) buffers: [u32; 2],
    pub(crate) format: DXGI_FORMAT,
    pub(crate) rect: [u32; 4],
    pub(crate) own: [u32; 2],
    pub(crate) hudless: Option<Arc<hudless::Picture>>,
    pub(crate) read_now: bool,
}

pub(crate) fn before_present(list: &ID3D12GraphicsCommandList, shown: Shown) {
    if !taken() {
        return;
    }
    let _zone = kelvaroq_tracy::zone!("frame generation: hand a frame to AMD's swap chain");
    let mut route = held(&ROUTE);
    let Some(r) = route.as_mut() else { return };
    let rect = match rules::plan(
        dlssfg::fsr_asked(),
        shown.read_now,
        shown.rect,
        shown.own,
        shown.buffers,
    ) {
        Ok(rect) => rect,
        Err(why) => {
            match why {
                rules::Plain::NotAsked => &NOT_ASKED,
                rules::Plain::ReadNow => &READ_NOW,
                rules::Plain::Placed => &PLACED,
            }
            .fetch_add(1, Relaxed);
            r.off("FSR frame generation not asked for, or this frame not to be generated");
            return;
        }
    };
    let Ok(frame) = dlssfg::handed(!r.on) else {
        NO_FRAME.fetch_add(1, Relaxed);
        r.off("a frame without the upscaler's inputs or camera");
        return;
    };
    let made = Made {
        buffers: shown.buffers,
        format: shown.format.0,
        render: frame.depth_size,
        flags: fsrfg::flags(
            frame.depth_inverted,
            frame.vectors_jittered,
            frame.vectors_at_output,
            shown.format,
        ),
    };
    if !r.context_for(made) {
        r.off("no frame generation context");
        return;
    }
    let now = Instant::now();
    let frame_ms = r
        .last
        .replace(now)
        .map_or(0.0, |last| now.duration_since(last).as_secs_f32() * 1000.0);
    let hudless = shown
        .hudless
        .filter(|_| rules::hudless_fits(shown.own, shown.buffers));
    let [right, up, forward, position] = frame.axes;
    let handed = fsrfg::Handed {
        depth: &frame.depth,
        vectors: &frame.vectors,
        render: frame.depth_size,
        jitter: frame.jitter,
        vectors_scale: frame.given_vectors_scale,
        planes: frame.given_planes,
        fov: frame.given_fov,
        frame_ms,
        reset: frame.reset || !r.on,
        position,
        up,
        right,
        forward,
        rect,
        hudless: hudless.as_ref().map(|h| &h.texture),
    };
    let gave_hudless = handed.hudless.is_some();
    let Some((context, _)) = r.context.as_ref() else {
        return;
    };
    match context.hand_over(list, r.proxy.as_raw(), &handed) {
        Ok(()) => {
            HANDED.fetch_add(1, Relaxed);
            let keep: Arc<dyn Any + Send + Sync> = Arc::new((frame.keep, hudless));
            r.held.push_back(keep);
            while r.held.len() > HELD_FRAMES {
                if let Some(old) = r.held.pop_front() {
                    crate::host::retire(old);
                }
            }
            if !r.on {
                r.on = true;
                dlssfg::generated_by_swap_chain(1);
                tracing::info!(
                    buffers = format_args!("{}x{}", shown.buffers[0], shown.buffers[1]),
                    rect = ?rect,
                    hudless = gave_hudless,
                    "FSR frame generation on AMD's swap chain: on"
                );
            }
        }
        Err(why) => {
            FAILED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::error!(
                    "FSR frame generation on AMD's swap chain: {why}; the frame is shown as it is (said once; counted)"
                );
            }
            r.on = true;
            r.off("a hand-over failed");
        }
    }
}

pub(crate) fn submitted() {
    if taken()
        && crate::presentation::antilag::proxy_pending()
        && let Some(r) = held(&ROUTE).as_ref()
    {
        crate::presentation::antilag::give_to_swap_chain(&r.proxy, r.on);
    }
}

pub(crate) fn present_plain() {
    if !taken() {
        return;
    }
    if let Some(r) = held(&ROUTE).as_mut() {
        r.off("a present of the layer's own");
        crate::presentation::antilag::give_to_swap_chain(&r.proxy, false);
    }
}

impl Route {
    fn context_for(&mut self, made: Made) -> bool {
        if self.context.as_ref().is_some_and(|(_, m)| *m == made) {
            return true;
        }
        if self.refused == Some(made) {
            return false;
        }
        self.off("a frame generation context for other pictures");
        if let Some((old, _)) = self.context.take() {
            crate::host::retire(old);
        }
        let format = DXGI_FORMAT(made.format);
        match fsrfg::Context::make(made.buffers, format, made.render, made.flags, None) {
            Ok(context) => {
                tracing::info!(
                    buffers = format_args!("{}x{} format {}", made.buffers[0], made.buffers[1], made.format),
                    render = format_args!("{}x{}", made.render[0], made.render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    version = %context.provider.label(),
                    from_driver = context.provider.from_driver(),
                    card_memory_mb = context.memory / (1 << 20),
                    "FSR frame generation on AMD's swap chain: context made"
                );
                self.context = Some((context, made));
                true
            }
            Err(why) => {
                tracing::error!(
                    buffers = format_args!(
                        "{}x{} format {}",
                        made.buffers[0], made.buffers[1], made.format
                    ),
                    render = format_args!("{}x{}", made.render[0], made.render[1]),
                    "FSR frame generation on AMD's swap chain: {why}; not asked again for these pictures"
                );
                self.refused = Some(made);
                false
            }
        }
    }

    fn off(&mut self, why: &str) {
        if !self.on {
            return;
        }
        self.on = false;
        self.last = None;
        dlssfg::generated_by_swap_chain(0);
        if let Some((context, _)) = self.context.as_ref()
            && let Err(e) = context.hand_nothing(self.proxy.as_raw())
        {
            tracing::warn!("FSR frame generation on AMD's swap chain: {e}");
        }
        tracing::info!("FSR frame generation on AMD's swap chain: off ({why})");
    }
}

pub(crate) fn status(version: &str) -> String {
    if held(&ROUTE).as_ref().is_some_and(|r| r.on) {
        format!("FSR generates 1 to each frame (2x), by {version}, on AMD's swap chain.")
    } else {
        "FSR on AMD's swap chain: from the next frame of play.".to_owned()
    }
}

pub(crate) fn line() {
    if !taken() {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed);
    let handed = take(&HANDED);
    let (not_asked, read_now, placed, no_frame, failed) = (
        take(&NOT_ASKED),
        take(&READ_NOW),
        take(&PLACED),
        take(&NO_FRAME),
        take(&FAILED),
    );
    if handed + not_asked + read_now + placed + no_frame + failed == 0 {
        return;
    }
    tracing::debug!(
        "FSR frame generation on AMD's swap chain since the last line: {handed} frames handed over; shown as they are: \
         {not_asked} not asked for, {read_now} read back at once, {placed} not at their own size in the buffer, {no_frame} \
         without the upscaler's inputs or camera, {failed} refused by the runtime"
    );
}
