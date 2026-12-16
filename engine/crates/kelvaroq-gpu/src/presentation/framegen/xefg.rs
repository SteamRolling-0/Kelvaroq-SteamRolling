// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod abi;
pub(crate) mod low_latency;

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D12::ID3D12CommandQueue;
use windows::Win32::Graphics::Dxgi::{DXGI_SWAP_CHAIN_DESC1, IDXGIFactory2, IDXGISwapChain3};
use windows::core::Interface;

use crate::presentation::framegen::dlssfg;

struct Runtime {
    fg: abi::Fg,
    xell: abi::Xell,
    fg_handle: usize,
    xell_handle: usize,
    versions: String,
}

unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
static PROXIED: AtomicBool = AtomicBool::new(false);
static GAVE_UP: AtomicBool = AtomicBool::new(false);
static WHY_NOT: OnceLock<String> = OnceLock::new();
static MOST: AtomicU32 = AtomicU32::new(0);
static GENERATION: Mutex<Generation> = Mutex::new(Generation::new());

const STRIKES: u32 = 8;

struct Generation {
    on: bool,
    count: u32,
    strikes: u32,
    kept: VecDeque<Arc<dyn Any + Send + Sync>>,
    frames: u64,
    handed: u64,
    without_inputs: u64,
    other_flags: u64,
    shown: u64,
    result: i32,
    owed: u32,
    requested: u32,
    seen: Seen,
    confirmed: super::confirmed::Tally,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Seen {
    generated: u64,
    hidden: u64,
    failed: u64,
    disabled: u64,
    alone: u64,
    no_id: u64,
    refused: u64,
}

impl Seen {
    fn confirm(&mut self, shown: bool, read: i32, status: abi::PresentStatus, most: u32) -> u32 {
        let extra = status.presented.saturating_sub(1);
        if !shown {
            self.hidden += 1;
        } else if !abi::succeeded(read) || !abi::succeeded(status.result) || extra > most {
            self.failed += 1;
        } else if status.enabled == 0 {
            self.disabled += 1;
        } else if extra == 0 {
            self.alone += 1;
        } else {
            self.generated += u64::from(extra);
            return extra;
        }
        0
    }
}

fn confirm_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_XEFG_PRESENT_STATUS").as_deref() != Ok("0"))
}

impl Generation {
    const fn new() -> Self {
        Generation {
            on: false,
            count: 0,
            strikes: 0,
            kept: VecDeque::new(),
            frames: 0,
            handed: 0,
            without_inputs: 0,
            other_flags: 0,
            shown: 0,
            result: 0,
            owed: 0,
            requested: 0,
            seen: Seen {
                generated: 0,
                hidden: 0,
                failed: 0,
                disabled: 0,
                alone: 0,
                no_id: 0,
                refused: 0,
            },
            confirmed: super::confirmed::Tally::new(),
        }
    }
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

static CHOSEN: AtomicBool = AtomicBool::new(false);

pub fn choose_at_start(xess: bool) {
    CHOSEN.store(xess, Relaxed);
}

pub fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("KELVAROQ_FRAME_GENERATOR").ok() {
        Some(word) => asked_by(Some(&word)),
        None => CHOSEN.load(Relaxed),
    })
}

fn asked_by(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("xess"))
}

pub(crate) fn live() -> bool {
    PROXIED.load(Relaxed) && !GAVE_UP.load(Relaxed)
}

pub(crate) fn on() -> bool {
    live() && held(&GENERATION).on
}

pub(crate) fn generates() -> bool {
    live() && asked_count() > 0
}

fn asked_count() -> u32 {
    within_most(dlssfg::asked_for_streamline().1, MOST.load(Relaxed))
}

fn within_most(asked: u32, most: u32) -> u32 {
    asked.min(most)
}

fn held_within(reported: u32, bound: Option<u32>) -> u32 {
    bound.map_or(reported, |b| reported.min(b))
}

pub fn offered() -> Option<u32> {
    live().then(|| MOST.load(Relaxed))
}

pub fn unavailable() -> Option<&'static str> {
    WHY_NOT.get().map(String::as_str)
}

pub fn status() -> String {
    let now = {
        let g = held(&GENERATION);
        (g.on, g.count)
    };
    status_of(unavailable(), live(), now)
}

fn status_of(why: Option<&str>, live: bool, (on, count): (bool, u32)) -> String {
    match why {
        Some(why) => format!("XeSS: not there: {why}."),
        None if !live => "XeSS: taken at the next start.".to_owned(),
        None if on && count > 0 => {
            format!("XeSS generates {count} to each frame ({}x).", count + 1)
        }
        None => "XeSS: taken at the title's next present.".to_owned(),
    }
}

fn published(on: bool, count: u32) -> u32 {
    if on { count } else { 0 }
}

pub fn version() -> Option<String> {
    RUNTIME.get()?.as_ref().ok().map(|r| r.versions.clone())
}

fn not_taken(why: String) {
    tracing::warn!("XeSS frame generation: not taken: {why}");
    let _ = WHY_NOT.set(why);
}

unsafe extern "C" fn fg_log(message: *const c_char, level: i32, _user: *mut c_void) {
    log_line("XeSS frame generation", message, level);
}

unsafe extern "C" fn xell_log(message: *const c_char, level: i32) {
    log_line("Xe Low Latency", message, level);
}

fn log_line(who: &str, message: *const c_char, level: i32) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if message.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy();
    let kind = if level >= 3 { "error" } else { "warning" };
    tracing::warn!(kind, "{who}: the runtime says: {}", text.trim_end());
}

fn runtime() -> Option<&'static Runtime> {
    if !asked() {
        return None;
    }
    RUNTIME
        .get_or_init(|| {
            let made = make_runtime();
            if let Err(why) = &made {
                not_taken(why.clone());
            }
            made
        })
        .as_ref()
        .ok()
}

fn make_runtime() -> Result<Runtime, String> {
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let folder = crate::presentation::upscale::xess::folder()?;
    let xell = abi::load_xell(&folder).map_err(|e| format!("{}: {e}", abi::LOW_LATENCY))?;
    let fg = abi::load_fg(&folder).map_err(|e| format!("{}: {e}", abi::FRAME_GENERATION))?;
    super::xefg_mfg::prepare(fg.module).map_err(|e| format!("{}: {e}", abi::FRAME_GENERATION))?;
    let device = host.device.as_raw();
    let mut xell_handle: abi::Handle = std::ptr::null_mut();
    let made = unsafe { (xell.create)(device, &mut xell_handle) };
    if !abi::succeeded(made) || xell_handle.is_null() {
        return Err(format!("Xe Low Latency refused the card ({made})"));
    }
    let mut fg_handle: abi::Handle = std::ptr::null_mut();
    let made = unsafe { (fg.create)(device, &mut fg_handle) };
    if !abi::succeeded(made) || fg_handle.is_null() {
        unsafe { (xell.destroy)(xell_handle) };
        return Err(format!("{} ({made})", abi::fg_words(made)));
    }
    let (mut fg_version, mut xell_version) = (abi::Version::default(), abi::Version::default());
    let linked = unsafe {
        (fg.version)(&mut fg_version);
        (xell.version)(&mut xell_version);
        (fg.logging)(fg_handle, abi::LOG_WARNING, fg_log, std::ptr::null_mut());
        (xell.logging)(xell_handle, abi::LOG_WARNING, xell_log);
        (xell.sleep_mode)(xell_handle, &abi::sleep_params(1));
        (fg.latency)(fg_handle, xell_handle)
    };
    if !abi::succeeded(linked) {
        unsafe {
            (fg.destroy)(fg_handle);
            (xell.destroy)(xell_handle);
        }
        return Err(format!(
            "Xe Low Latency not linked to frame generation: {} ({linked})",
            abi::fg_words(linked)
        ));
    }
    let versions = format!(
        "frame generation {}, low latency {}",
        abi::version_text(fg_version).as_deref().unwrap_or("?"),
        abi::version_text(xell_version).as_deref().unwrap_or("?")
    );
    tracing::info!(folder = %folder.display(), "XeSS frame generation: {versions} loaded; the card accepted");
    Ok(Runtime {
        fg,
        xell,
        fg_handle: fg_handle as usize,
        xell_handle: xell_handle as usize,
        versions,
    })
}

pub(crate) fn swap_chain(
    factory: &IDXGIFactory2,
    queue: &ID3D12CommandQueue,
    hwnd: HWND,
    desc: &DXGI_SWAP_CHAIN_DESC1,
) -> Option<IDXGISwapChain3> {
    if PROXIED.load(Relaxed) {
        give_up("the swap chain was made again".to_owned());
        return None;
    }
    let rt = runtime()?;
    let params = abi::InitParams {
        swap_chain: std::ptr::null_mut(),
        flags: init_flags(),
        most_interpolated: abi::MOST_SUPPORTED,
        creation_node_mask: 1,
        visible_node_mask: 1,
        buffer_heap: std::ptr::null_mut(),
        buffer_heap_offset: 0,
        texture_heap: std::ptr::null_mut(),
        texture_heap_offset: 0,
        pipeline_library: std::ptr::null_mut(),
        ui_mode: abi::UI_AUTO,
    };
    let handle = rt.fg_handle as abi::Handle;
    let made = unsafe {
        (rt.fg.init_from_desc)(
            handle,
            hwnd.0,
            std::ptr::from_ref(desc).cast(),
            std::ptr::null(),
            queue.as_raw(),
            factory.as_raw(),
            &params,
        )
    };
    if !abi::succeeded(made) {
        not_taken(format!(
            "the proxy of the swap chain was not made: {} ({made})",
            abi::fg_words(made)
        ));
        return None;
    }
    let mut given = params;
    let mut proxy: *mut c_void = std::ptr::null_mut();
    let (read, got) = unsafe {
        (
            (rt.fg.init_params)(handle, &mut given),
            (rt.fg.swap_chain_ptr)(handle, &IDXGISwapChain3::IID, &mut proxy),
        )
    };
    if !abi::succeeded(got) || proxy.is_null() {
        not_taken(format!(
            "the runtime gave no proxy of the swap chain: {} ({got})",
            abi::fg_words(got)
        ));
        return None;
    }
    let reported = if abi::succeeded(read) {
        given.most_interpolated
    } else {
        1
    };
    let most = held_within(reported, super::xefg_mfg::ceiling());
    if super::xefg_mfg::unlocked() && reported < super::xefg_mfg::MOST_GENERATED {
        tracing::warn!(
            reported,
            "XeSS frame generation: the unlocked runtime reports fewer generated frames than unlocked"
        );
    }
    MOST.store(most, Relaxed);
    PROXIED.store(true, Relaxed);
    tracing::info!(
        most_generated = most,
        reported,
        unlocked = super::xefg_mfg::unlocked(),
        flags = format_args!("{:#x}", params.flags),
        "XeSS frame generation: the swap chain is the runtime's proxy; at most {}x",
        most + 1
    );
    Some(unsafe { IDXGISwapChain3::from_raw(proxy) })
}

fn init_flags() -> u32 {
    abi::INVERTED_DEPTH
}

fn fits(flags: u32, depth_inverted: bool, vectors_jittered: bool) -> bool {
    (flags & abi::INVERTED_DEPTH != 0) == depth_inverted
        && (flags & abi::JITTERED_MV != 0) == vectors_jittered
}

fn constants(f: &dlssfg::Handed) -> abi::FrameConstants {
    frame_constants(
        &f.world_to_view,
        &f.view_to_clip,
        f.jitter,
        f.vectors_scale,
        f.vectors_size,
        f.reset,
    )
}

fn frame_constants(
    view: &[[f32; 4]; 4],
    projection: &[[f32; 4]; 4],
    jitter: [f32; 2],
    fraction: [f32; 2],
    vectors: [u32; 2],
    reset: bool,
) -> abi::FrameConstants {
    abi::FrameConstants {
        view: abi::rows(view),
        projection: abi::rows(projection),
        jitter,
        vectors_scale: [0, 1].map(|i| fraction[i] * vectors[i] as f32),
        reset_history: u32::from(reset),
        frame_ms: 0.0,
    }
}

pub(crate) struct Shown {
    pub(crate) back: *mut c_void,
    pub(crate) buffers: [u32; 2],
    pub(crate) rect: [u32; 4],
    pub(crate) hudless: Option<Arc<super::hudless::Picture>>,
}

fn tags_of(
    depth: [u32; 2],
    vectors: [u32; 2],
    rect: [u32; 4],
    buffers: [u32; 2],
    hudless: bool,
) -> super::frame_tags::FrameTags<(u32, [u32; 4])> {
    let mut tags = super::frame_tags::FrameTags::from([
        (abi::RES_DEPTH, [0, 0, depth[0], depth[1]]),
        (abi::RES_MOTION_VECTORS, [0, 0, vectors[0], vectors[1]]),
    ]);
    let whole = rect == [0, 0, buffers[0], buffers[1]];
    if hudless && whole {
        tags.push((abi::RES_HUDLESS, rect));
    }
    if !whole {
        tags.push((abi::RES_BACKBUFFER, rect));
    }
    tags
}

pub(crate) fn before_present(frame: u64, trace: &mut super::trace::Frame, shown: Shown) {
    if !live() {
        return;
    }
    let Some(rt) = RUNTIME.get().and_then(|r| r.as_ref().ok()) else {
        return;
    };
    let _zone = kelvaroq_tracy::zone!("XeSS frame generation: the frame handed over");
    let mut g = held(&GENERATION);
    g.frames += 1;
    g.requested = dlssfg::asked_for_streamline().1;
    let count = within_most(g.requested, MOST.load(Relaxed));
    let taken = dlssfg::handed(!g.on);
    trace.proxy("XeSS", &taken);
    let id = frame as u32;
    let handle = rt.fg_handle as abi::Handle;
    if id != 0 {
        let set = unsafe { (rt.fg.present_id)(handle, id) };
        if !abi::succeeded(set) {
            g.seen.refused += 1;
        }
    } else {
        g.seen.no_id += 1;
    }
    if id == 0 || count == 0 {
        trace.note(|d| d.decision = if count == 0 { "bypass" } else { "no_frame_id" });
        switch(rt, &mut g, 0);
        return;
    }
    let inputs = match taken {
        Ok(f) if !trace.read_now => Some(f),
        _ => None,
    };
    let Some(f) = inputs else {
        g.without_inputs += 1;
        switch(rt, &mut g, 0);
        return;
    };
    if !fits(init_flags(), f.depth_inverted, f.vectors_jittered) {
        trace.note(|d| d.decision = "flags");
        g.other_flags += 1;
        switch(rt, &mut g, 0);
        return;
    }
    let hudless = shown.hudless.as_ref().map(|p| p.texture.as_raw());
    let mut refused = None;
    for (kind, [left, top, width, height]) in tags_of(
        f.depth_size,
        f.vectors_size,
        shown.rect,
        shown.buffers,
        hudless.is_some(),
    ) {
        let (resource, state) = match kind {
            abi::RES_DEPTH => (f.depth.as_raw(), f.state),
            abi::RES_MOTION_VECTORS => (f.vectors.as_raw(), f.state),
            abi::RES_HUDLESS => {
                trace.note(|d| d.hudless = true);
                (hudless.unwrap_or(std::ptr::null_mut()), super::hudless::REST.0 as u32)
            }
            _ => (shown.back, 0),
        };
        let data = abi::ResourceData {
            kind,
            validity: abi::UNTIL_NEXT_PRESENT,
            base: abi::Size { x: left, y: top },
            size: abi::Size {
                x: width,
                y: height,
            },
            resource,
            state,
        };
        let result = unsafe { (rt.fg.tag)(handle, std::ptr::null_mut(), id, &data) };
        if !abi::succeeded(result) {
            refused.get_or_insert(result);
        }
    }
    let constants = constants(&f);
    let set = unsafe { (rt.fg.constants)(handle, id, &constants) };
    if !abi::succeeded(set) {
        refused.get_or_insert(set);
    }
    if let Some(result) = refused {
        trace.note(|d| d.decision = "tags_refused");
        g.seen.refused += 1;
        g.strikes += 1;
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed) < 8 {
            tracing::warn!(
                frame,
                result,
                "XeSS frame generation: a frame's tags or constants refused ({}): off for this present",
                abi::fg_words(result)
            );
        }
        switch(rt, &mut g, 0);
        if g.strikes >= STRIKES {
            drop(g);
            give_up(format!(
                "{STRIKES} frames' tags or constants refused in a row"
            ));
        }
        return;
    }
    g.strikes = 0;
    switch(rt, &mut g, count);
    trace.note(|d| d.decision = if g.on { "handed" } else { "enable_failed" });
    g.handed += 1;
    let keep: Arc<dyn Any + Send + Sync> = Arc::new((f.keep, shown.hudless));
    g.kept.push_back(keep);
    while g.kept.len() > KEPT {
        if let Some(old) = g.kept.pop_front() {
            crate::host::retire(old);
        }
    }
}

pub(super) const KEPT: usize = 6;

fn switch(rt: &Runtime, g: &mut Generation, count: u32) {
    let was = (g.on, g.count);
    turn(rt, g, count);
    if was != (g.on, g.count) {
        g.confirmed.clear();
        super::confirmed::publish(None);
    }
    dlssfg::through_xess(published(g.on, g.count));
}

fn turn(rt: &Runtime, g: &mut Generation, count: u32) {
    let handle = rt.fg_handle as abi::Handle;
    if count == 0 {
        if g.on {
            unsafe { (rt.fg.enabled)(handle, 0) };
            g.on = false;
            g.owed = 0;
        }
        return;
    }
    if g.count != count {
        let set = unsafe { (rt.fg.interpolated)(handle, count) };
        if abi::succeeded(set) {
            g.count = count;
        } else {
            g.seen.refused += 1;
            refused_once(count, set, "the count");
        }
    }
    if !g.on {
        let set = unsafe { (rt.fg.enabled)(handle, 1) };
        g.on = abi::succeeded(set);
        if !g.on {
            g.seen.refused += 1;
            refused_once(count, set, "turning it on");
        }
        static SAID: AtomicBool = AtomicBool::new(false);
        if g.on && !SAID.swap(true, Relaxed) {
            tracing::info!(
                count,
                "XeSS frame generation: on for the first time, {}x",
                count + 1
            );
        }
    }
}

fn refused_once(count: u32, result: i32, what: &str) {
    static SAID: AtomicU32 = AtomicU32::new(0);
    let bit = 1u32 << count.min(31);
    if SAID.fetch_or(bit, Relaxed) & bit == 0 {
        tracing::warn!(
            count,
            result,
            unlocked = super::xefg_mfg::unlocked(),
            "XeSS frame generation: the runtime refused {what} at {}x ({}): the count before stays",
            count + 1,
            abi::fg_words(result)
        );
    }
}

fn give_up(why: String) {
    if GAVE_UP.swap(true, Relaxed) {
        return;
    }
    if let Some(rt) = RUNTIME.get().and_then(|r| r.as_ref().ok()) {
        switch(rt, &mut held(&GENERATION), 0);
    }
    not_taken(format!("given up: {why}"));
}

pub(crate) fn after_present(shown: bool, trace: &mut super::trace::Frame) {
    if !live() {
        return;
    }
    let Some(rt) = RUNTIME.get().and_then(|r| r.as_ref().ok()) else {
        return;
    };
    let mut g = held(&GENERATION);
    if !g.on {
        return;
    }
    let mut status = abi::PresentStatus::default();
    let read = unsafe { (rt.fg.status)(rt.fg_handle as abi::Handle, &mut status) };
    let count = g.count;
    let extra = g.seen.confirm(shown, read, status, count);
    if shown {
        g.confirmed.push(extra);
        super::confirmed::publish(Some(&g.confirmed));
    }
    if !abi::succeeded(read) {
        return;
    }
    trace.note(|d| d.provider = Some((i64::from(status.result), status.presented)));
    g.shown += u64::from(status.presented);
    crate::overlay::presents::provider(status.presented);
    if shown {
        let more = if confirm_on() { extra } else { super::streamline::shown_more(&mut g.owed, status.presented) };
        if more > 0 {
            crate::overlay::presents::generated(more);
        }
    }
    if status.result != g.result {
        g.result = status.result;
        tracing::info!(
            result = status.result,
            "XeSS frame generation: {}",
            abi::fg_words(status.result)
        );
    }
}

pub(crate) fn swap_chain_changing() {
    if !live() {
        return;
    }
    if let Some(rt) = RUNTIME.get().and_then(|r| r.as_ref().ok()) {
        switch(rt, &mut held(&GENERATION), 0);
    }
}

pub(crate) fn line() {
    if !asked() {
        return;
    }
    let mut g = held(&GENERATION);
    if !live() {
        return;
    }
    let shown = if g.handed > 0 {
        g.shown as f64 / g.handed as f64
    } else {
        0.0
    };
    tracing::info!(
        on = g.on,
        count = g.count,
        frames = g.frames,
        handed = g.handed,
        without_inputs = g.without_inputs,
        other_flags = g.other_flags,
        shown_per_frame = format_args!("{shown:.2}"),
        "XeSS frame generation: the last 5 s (frames handed over; pictures shown per frame handed over)"
    );
    let seen = g.seen;
    tracing::info!(
        requested = g.requested,
        most = MOST.load(Relaxed),
        set = g.count,
        confirmed = format_args!("{:.2}", g.confirmed.hundredths().map_or(0.0, |n| f64::from(n) / 100.0)),
        generated = seen.generated,
        hidden = seen.hidden,
        failed = seen.failed,
        disabled = seen.disabled,
        alone = seen.alone,
        no_id = seen.no_id,
        refused = seen.refused,
        unlocked = super::xefg_mfg::unlocked(),
        "XeSS frame generation: count asked, most, count set and generated pictures confirmed per title frame shown; \
         the runtime's word on the last 5 s"
    );
    (g.frames, g.handed, g.without_inputs, g.other_flags, g.shown) = (0, 0, 0, 0, 0);
    g.seen = Seen::default();
}

pub(crate) fn xell_ready() -> bool {
    runtime().is_some()
}

fn xell_context() -> Option<(&'static abi::Xell, abi::Handle)> {
    if let Some(rt) = runtime() {
        return Some((&rt.xell, rt.xell_handle as abi::Handle));
    }
    low_latency::context()
}

pub(crate) fn xell_mode(mode: u32) -> bool {
    let Some((xell, handle)) = xell_context() else { return false };
    abi::succeeded(unsafe { (xell.sleep_mode)(handle, &abi::sleep_params(mode)) })
}

pub(crate) fn xell_sleep(frame: u64) -> bool {
    let Some((xell, handle)) = xell_context() else { return false };
    abi::succeeded(unsafe { (xell.sleep)(handle, frame as u32) })
}

pub(crate) fn xell_marker(frame: u64, kind: u32) -> bool {
    let Some((xell, handle)) = xell_context() else { return false };
    abi::succeeded(unsafe { (xell.marker)(handle, frame as u32, kind) })
}
