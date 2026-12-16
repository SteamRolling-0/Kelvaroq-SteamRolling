// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::host::SwapChain;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::core::Interface;

mod nvapi;
mod sleep_guard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Driver {
    None,
    Reflex,
    Xell,
    AntiLag,
}

#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,
    minimum_interval_us: u32,
    use_markers: u8,
    use_min_queue_time: u8,
    reserved: [u8; 30],
}

#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    reserved0: u64,
    reserved: [u8; 56],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

const fn make_version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    SimulationStart = 0,
    SimulationEnd = 1,
    SubmitStart = 2,
    SubmitEnd = 3,
    PresentStart = 4,
    PresentEnd = 5,
}

struct Api {
    device: usize,
    calls: Calls,
}

enum Calls {
    Nvapi {
        set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
        sleep: unsafe extern "C" fn(*mut c_void) -> i32,
        marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
        latency: Option<unsafe extern "C" fn(*mut c_void, *mut LatencyResult) -> i32>,
    },
    Streamline,
    Xell,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,
    Boost = 2,
}

static API: OnceLock<Result<Api, String>> = OnceLock::new();
static MODE_SETTING: AtomicU8 = AtomicU8::new(Mode::On as u8);
static LAST_SLEEP_MODE: AtomicU8 = AtomicU8::new(UNSET);
static LOW_LATENCY_ON: AtomicBool = AtomicBool::new(false);
const UNSET: u8 = u8::MAX;

pub fn set(mode: Mode) {
    MODE_SETTING.store(mode as u8, Relaxed);
}

pub fn requested() -> Mode {
    match MODE_SETTING.load(Relaxed) {
        0 => Mode::Off,
        2 => Mode::Boost,
        _ => Mode::On,
    }
}

fn resolve_mode() -> u8 {
    resolved(
        MODE_SETTING.load(Relaxed),
        sleep_guard::tripped(),
        generating,
    )
}

fn resolved(asked: u8, tripped: bool, generating: impl FnOnce() -> bool) -> u8 {
    if tripped {
        Mode::Off as u8
    } else if asked == Mode::Off as u8 && generating() {
        Mode::On as u8
    } else {
        asked
    }
}

fn generating() -> bool {
    use crate::presentation::framegen::{dlssfg, fsrswap, streamline, xefg};
    generating_of(
        dlssfg::generated_each(),
        streamline::generates(),
        xefg::generates(),
        fsr_swap_chain_counts() && fsrswap::generates(),
    )
}

pub fn generating_of(layer_each: u32, streamline: bool, xess: bool, fsr_swap_chain: bool) -> bool {
    layer_each > 0 || streamline || xess || fsr_swap_chain
}

pub fn fg_latency() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = fg_latency_by(std::env::var("KELVAROQ_FG_LATENCY").ok().as_deref());
        if !on {
            tracing::info!("latency: frame generation's low latency rules of test.37 (KELVAROQ_FG_LATENCY=0)");
        }
        on
    })
}

pub fn fg_latency_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn fsr_swap_chain_counts() -> bool {
    fg_latency()
}

pub fn held_by_frame_generation() -> bool {
    MODE_SETTING.load(Relaxed) == Mode::Off as u8 && generating()
}

fn reflex_backend(nvidia: bool, xell: bool) -> bool {
    nvidia && !xell
}

pub fn offered_on(nvidia: bool) -> bool {
    let xell = matches!(API.get(), Some(Ok(Api { calls: Calls::Xell, .. })));
    reflex_backend(nvidia, xell) && unavailable().is_none()
}

pub(crate) fn in_effect() -> Option<Mode> {
    use crate::overlay::adapter;
    if *adapter::ENABLED && !offered_on(adapter::current().is_some_and(adapter::nvidia)) {
        return None;
    }
    if !matches!(API.get(), Some(Ok(_))) {
        return None;
    }
    Some(given_mode())
}

fn given_mode() -> Mode {
    match LAST_SLEEP_MODE.load(Relaxed) {
        _ if !LOW_LATENCY_ON.load(Relaxed) => Mode::Off,
        given if given == Mode::Boost as u8 => Mode::Boost,
        given if given == Mode::On as u8 => Mode::On,
        _ => Mode::Off,
    }
}

pub(crate) fn xell_alone_in_effect() -> Option<Mode> {
    let xell = matches!(API.get(), Some(Ok(Api { calls: Calls::Xell, .. })));
    (xell && crate::presentation::framegen::xefg::low_latency::context_made()).then(given_mode)
}

pub(crate) fn sleeps_through_xell() -> bool {
    LOW_LATENCY_ON.load(Relaxed) && matches!(API.get(), Some(Ok(Api { calls: Calls::Xell, .. })))
}

pub(crate) fn pacer(anti_lag: bool) -> Driver {
    let active = LOW_LATENCY_ON.load(Relaxed);
    tick_driver(anti_lag, API.get().and_then(|a| a.as_ref().ok()).filter(|_| active))
}

fn tick_driver(anti_lag: bool, api: Option<&Api>) -> Driver {
    match api.map(|a| &a.calls) {
        Some(Calls::Xell) => Driver::Xell,
        Some(_) => Driver::Reflex,
        None if anti_lag => Driver::AntiLag,
        None => Driver::None,
    }
}

pub fn unavailable() -> Option<&'static str> { API.get()?.as_ref().err().map(String::as_str) }

pub fn status() -> String {
    let wanted = resolve_mode();
    if LAST_SLEEP_MODE.load(Relaxed) != wanted {
        return "Given to the driver at the title's next frame.".to_owned();
    }
    match API.get() {
        Some(Err(why)) if wanted != Mode::Off as u8 => format!("Not there: {why}."),
        _ if wanted != Mode::Off as u8 && !LOW_LATENCY_ON.load(Relaxed) => "The driver refused the mode.".to_owned(),
        _ if sleep_guard::tripped() => "Off: the driver's sleep held the frames.".to_owned(),
        _ if held_by_frame_generation() => "On while frame generation makes frames.".to_owned(),
        _ => String::new(),
    }
}

fn api() -> Option<&'static Api> {
    let wanted = resolve_mode();
    if LAST_SLEEP_MODE.load(Relaxed) != wanted {
        apply_sleep_mode(wanted);
    }
    if LOW_LATENCY_ON.load(Relaxed) { API.get()?.as_ref().ok() } else { None }
}

#[cold]
fn apply_sleep_mode(wanted: u8) {
    static SLEEP_MODE_LOCK: Mutex<()> = Mutex::new(());
    let _one = SLEEP_MODE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if LAST_SLEEP_MODE.load(Relaxed) == wanted {
        return;
    }
    let on = wanted != Mode::Off as u8;
    let api = if on { Some(API.get_or_init(load_api)) } else { API.get() };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::warn!("graphics: reflex not applied: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            let boost = wanted == Mode::Boost as u8;
            let taken = match api.calls {
                Calls::Nvapi { set_sleep_mode, .. } => {
                    let mut mode = SleepMode {
                        version: make_version::<SleepMode>(),
                        low_latency: u8::from(on),
                        boost: u8::from(boost),
                        minimum_interval_us: 0,
                        use_markers: 1,
                        use_min_queue_time: 0,
                        reserved: [0; 30],
                    };
                    let status = unsafe { set_sleep_mode(api.device as *mut c_void, &mut mode) };
                    if status != 0 {
                        tracing::warn!(status, "graphics: reflex not applied: NvAPI_D3D_SetSleepMode refused the low latency mode");
                    }
                    status == 0
                }
                Calls::Streamline => crate::presentation::framegen::streamline::reflex_mode(u32::from(wanted)),
                Calls::Xell => crate::presentation::framegen::xefg::xell_mode(u32::from(wanted)),
            };
            if !taken {
                false
            } else if on {
                tracing::info!(
                    boost,
                    "Reflex: low latency mode on; the update thread sleeps before each game tick for as long as the driver says"
                );
                true
            } else {
                tracing::info!("Reflex: low latency mode off");
                false
            }
        }
    };
    LOW_LATENCY_ON.store(active, Relaxed);
    LAST_SLEEP_MODE.store(wanted, Relaxed);
}

fn load_api() -> Result<Api, String> {
    let host = crate::host::host().ok_or("no host device")?;
    if crate::presentation::framegen::xefg::xell_ready() {
        tracing::info!("Reflex: through Xe Low Latency (XeSS frame generation)");
        return Ok(Api { device: host.device.as_raw() as usize, calls: Calls::Xell });
    }
    if crate::presentation::framegen::streamline::reflex_ready() {
        tracing::info!("Reflex: through Streamline's Reflex and PC Latency (DLSS frame generation through Streamline)");
        return Ok(Api { device: host.device.as_raw() as usize, calls: Calls::Streamline });
    }
    if crate::presentation::framegen::xefg::low_latency::wanted() {
        crate::presentation::framegen::xefg::low_latency::open()?;
        tracing::info!("Reflex: through Xe Low Latency on its own (an Intel card)");
        return Ok(Api { device: host.device.as_raw() as usize, calls: Calls::Xell });
    }
    nvapi::load(host)
}

static FRAME_COUNTER: AtomicU64 = AtomicU64::new(0);

fn issue_frame_number() -> u64 {
    FRAME_COUNTER.fetch_add(1, Relaxed) + 1
}

static TICK_FRAME: AtomicU64 = AtomicU64::new(0);
static HEAP_FLIP_TICK: AtomicU64 = AtomicU64::new(0);

static PARKED_FRAME: AtomicU64 = AtomicU64::new(0);

type FrameTag = (u64, bool);

#[derive(Default)]
struct SubmitQueue {
    posted: VecDeque<FrameTag>,
    current: Option<FrameTag>,
}

const QUEUE_CAP: usize = 4;

fn lock_submit_queue() -> std::sync::MutexGuard<'static, SubmitQueue> {
    static SUBMIT_QUEUE: OnceLock<Mutex<SubmitQueue>> = OnceLock::new();
    SUBMIT_QUEUE.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

static SLEEP_COUNT: AtomicU64 = AtomicU64::new(0);
static SLEEP_TOTAL_US: AtomicU64 = AtomicU64::new(0);
static SLEEP_MAX_US: AtomicU64 = AtomicU64::new(0);
static TICK_NUMBERED: AtomicU64 = AtomicU64::new(0);
static SELF_NUMBERED: AtomicU64 = AtomicU64::new(0);
static SKIPPED_BY_RENDER: AtomicU64 = AtomicU64::new(0);
static SKIPPED_BY_SUBMIT: AtomicU64 = AtomicU64::new(0);
static NVAPI_REFUSALS: AtomicU64 = AtomicU64::new(0);

fn set_marker(api: &Api, frame: u64, kind: Kind) {
    let taken = match api.calls {
        Calls::Nvapi { marker, .. } => {
            let mut params = Marker { version: make_version::<Marker>(), frame, kind: kind as u32, reserved0: 0, reserved: [0; 56] };
            unsafe { marker(api.device as *mut c_void, &mut params) == 0 }
        }
        Calls::Streamline => crate::presentation::framegen::streamline::latency_marker(frame, kind as u32),
        Calls::Xell => crate::presentation::framegen::xefg::xell_marker(frame, kind as u32),
    };
    if !taken {
        NVAPI_REFUSALS.fetch_add(1, Relaxed);
    }
}

pub fn tick_begin() {
    crate::diag::stall::game_tick(true);
    let api = api();
    let anti_lag = super::antilag::take_input_sleep();
    SwapChain::pace_tick(tick_driver(anti_lag, api));
    let Some(api) = api else {
        if SwapChain::measuring_latency() {
            let frame = issue_frame_number();
            TICK_FRAME.store(frame, Relaxed);
            remember_tick(frame);
        }
        return;
    };
    let frame = {
        let _zone = kelvaroq_tracy::zone!("Reflex: the driver's sleep before the game tick");
        let before = Instant::now();
        let (frame, taken) = match api.calls {
            Calls::Nvapi { sleep, .. } => {
                let taken = unsafe { sleep(api.device as *mut c_void) } == 0;
                (issue_frame_number(), taken)
            }
            Calls::Streamline => {
                let frame = issue_frame_number();
                (frame, crate::presentation::framegen::streamline::reflex_sleep(frame))
            }
            Calls::Xell => {
                let frame = issue_frame_number();
                (frame, crate::presentation::framegen::xefg::xell_sleep(frame))
            }
        };
        if !taken {
            NVAPI_REFUSALS.fetch_add(1, Relaxed);
        }
        let slept = before.elapsed().as_micros() as u64;
        SLEEP_COUNT.fetch_add(1, Relaxed);
        SLEEP_TOTAL_US.fetch_add(slept, Relaxed);
        SLEEP_MAX_US.fetch_max(slept, Relaxed);
        if sleep_guard::note(slept) {
            let route = match api.calls {
                Calls::Nvapi { .. } => "NVAPI",
                Calls::Streamline => "Streamline",
                Calls::Xell => "Xe Low Latency",
            };
            tracing::warn!(
                route,
                slept_ms = slept / 1_000,
                "latency: the driver's sleep before the game tick lasted over {} ms {} times in a \
                 row; the low latency mode is off for the rest of the session \
                 (KELVAROQ_TICK_SLEEP_GUARD=0 keeps it)",
                sleep_guard::LONG_US / 1_000,
                sleep_guard::LIMIT,
            );
        }
        frame
    };
    TICK_FRAME.store(frame, Relaxed);
    remember_tick(frame);
    set_marker(api, frame, Kind::SimulationStart);
}

pub fn tick_end() {
    crate::diag::stall::game_tick(false);
    crate::diag::dark_entry::tick_finished();
    let frame = TICK_FRAME.swap(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        set_marker(api, frame, Kind::SimulationEnd);
    }
}

pub fn frame_built() {
    let frame = TICK_FRAME.load(Relaxed);
    if frame != 0 && HEAP_FLIP_TICK.swap(frame, Relaxed) != frame && PARKED_FRAME.swap(frame, Relaxed) != 0 {
        SKIPPED_BY_RENDER.fetch_add(1, Relaxed);
    }
}

pub fn frame_posted(token: u64) {
    crate::diag::dark_entry::posted(token);
    let built = PARKED_FRAME.swap(0, Relaxed);
    if token != 0 {
        SKIPPED_BY_RENDER.fetch_add(u64::from(built != 0), Relaxed);
        return;
    }
    if !LOW_LATENCY_ON.load(Relaxed) && !SwapChain::measuring_latency() {
        return;
    }
    let frame = if built != 0 { (built, true) } else { (issue_frame_number(), false) };
    let mut queue = lock_submit_queue();
    queue.posted.push_back(frame);
    while queue.posted.len() > QUEUE_CAP {
        queue.posted.pop_front();
        SKIPPED_BY_SUBMIT.fetch_add(1, Relaxed);
    }
}

pub(crate) fn submit_begin() {
    let api = api();
    if api.is_none() && !SwapChain::measuring_latency() {
        return;
    }
    let frame = {
        let mut queue = lock_submit_queue();
        let frame = queue.posted.pop_front().unwrap_or_else(|| (issue_frame_number(), false));
        queue.current = Some(frame);
        frame.0
    };
    if let Some(api) = api {
        set_marker(api, frame, Kind::SubmitStart);
    }
}

pub(crate) fn present_begin() -> u64 {
    let api = api();
    if api.is_none() && !SwapChain::measuring_latency() {
        PRESENTING.store(0, Relaxed);
        return 0;
    }
    let (frame, ticked) = lock_submit_queue().current.take().unwrap_or_else(|| (issue_frame_number(), false));
    if ticked { &TICK_NUMBERED } else { &SELF_NUMBERED }.fetch_add(1, Relaxed);
    if let Some(api) = api {
        set_marker(api, frame, Kind::SubmitEnd);
        set_marker(api, frame, Kind::PresentStart);
        PRESENTING.store(frame, Relaxed);
    } else {
        PRESENTING.store(0, Relaxed);
    }
    frame
}

static PRESENTING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn presenting() -> u64 {
    PRESENTING.load(Relaxed)
}

pub(crate) fn present_end(frame: u64) {
    if frame != 0 {
        if let Some(api) = api() {
            set_marker(api, frame, Kind::PresentEnd);
        }
        presented_since_tick(frame);
    }
}

static TICK_STARTS: Mutex<VecDeque<(u64, Instant)>> = Mutex::new(VecDeque::new());
const TICKS_KEPT: usize = 8;
static TIMED: AtomicU64 = AtomicU64::new(0);
static TIMED_TOTAL_US: AtomicU64 = AtomicU64::new(0);
static TIMED_MAX_US: AtomicU64 = AtomicU64::new(0);

fn remember_tick(frame: u64) {
    let mut ticks = TICK_STARTS.lock().unwrap_or_else(PoisonError::into_inner);
    if ticks.len() == TICKS_KEPT {
        ticks.pop_front();
    }
    ticks.push_back((frame, Instant::now()));
}

fn presented_since_tick(frame: u64) {
    let started = TICK_STARTS.lock().unwrap_or_else(PoisonError::into_inner).iter().find(|(f, _)| *f == frame).map(|(_, at)| *at);
    if let Some(at) = started {
        let us = at.elapsed().as_micros() as u64;
        SwapChain::simulation_presented(us);
        TIMED.fetch_add(1, Relaxed);
        TIMED_TOTAL_US.fetch_add(us, Relaxed);
        TIMED_MAX_US.fetch_max(us, Relaxed);
    }
}

#[repr(C)]
pub struct LatencyResult {
    version: u32,
    pub frames: [FrameReport; 64],
    reserved: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FrameReport {
    pub frame: u64,
    pub input_sample: u64,
    pub simulation_start: u64,
    pub simulation_end: u64,
    pub submit_start: u64,
    pub submit_end: u64,
    pub present_start: u64,
    pub present_end: u64,
    pub driver_start: u64,
    pub driver_end: u64,
    pub os_queue_start: u64,
    pub os_queue_end: u64,
    pub gpu_start: u64,
    pub gpu_end: u64,
    pub gpu_active_us: u32,
    pub gpu_frame_us: u32,
    pub camera_constructed: u64,
    pub cross_adapter_copy_us: u32,
    pub generated_frame_us: u32,
    reserved: [u8; 104],
}

const _: () = assert!(size_of::<FrameReport>() == 240 && size_of::<LatencyResult>() == 15_400);

impl Default for FrameReport {
    fn default() -> FrameReport {
        unsafe { std::mem::zeroed() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    pub frames: u32,
    pub to_present_ms: f64,
    pub to_card_end_ms: f64,
    pub card_active_ms: f64,
    pub generated_ms: f64,
    pub newest: u64,
}

pub fn report_of(frames: &[FrameReport], after: u64) -> Report {
    let mut r = Report { newest: after, ..Report::default() };
    let (mut present, mut card, mut active, mut generated, mut generated_n) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for f in frames.iter().filter(|f| f.frame > after) {
        r.newest = r.newest.max(f.frame);
        if f.simulation_start == 0 || f.present_end < f.simulation_start || f.gpu_end < f.simulation_start {
            continue;
        }
        r.frames += 1;
        present += f.present_end - f.simulation_start;
        card += f.gpu_end - f.simulation_start;
        active += u64::from(f.gpu_active_us);
        if f.generated_frame_us != 0 {
            generated += u64::from(f.generated_frame_us);
            generated_n += 1;
        }
    }
    if r.frames > 0 {
        let n = f64::from(r.frames) * 1e3;
        (r.to_present_ms, r.to_card_end_ms, r.card_active_ms) = (present as f64 / n, card as f64 / n, active as f64 / n);
    }
    if generated_n > 0 {
        r.generated_ms = generated as f64 / 1e3 / generated_n as f64;
    }
    r
}

fn driver_report() -> Option<Report> {
    static NEWEST: AtomicU64 = AtomicU64::new(0);
    let api = API.get()?.as_ref().ok()?;
    let Calls::Nvapi { latency: Some(latency), .. } = api.calls else { return None };
    let mut result: Box<LatencyResult> = Box::new(unsafe { std::mem::zeroed() });
    result.version = make_version::<LatencyResult>();
    if unsafe { latency(api.device as *mut c_void, &mut *result) } != 0 {
        return None;
    }
    let report = report_of(&result.frames, NEWEST.load(Relaxed));
    NEWEST.store(report.newest, Relaxed);
    Some(report)
}

pub(crate) fn line() {
    let driver = LOW_LATENCY_ON.load(Relaxed);
    if !driver && !SwapChain::measuring_latency() {
        return;
    }
    let sleeps = SLEEP_COUNT.swap(0, Relaxed);
    let slept = SLEEP_TOTAL_US.swap(0, Relaxed);
    tracing::debug!(
        "Reflex since the last line: {} sleeps before a game tick, {:.1} ms on average, the longest {:.1} ms; presents with a tick's frame number {} and with one of their own {}; built frames the render thread did not begin {} and posted ones the submit thread did not {}; calls refused {}",
        sleeps,
        slept as f64 / 1e3 / sleeps.max(1) as f64,
        SLEEP_MAX_US.swap(0, Relaxed) as f64 / 1e3,
        TICK_NUMBERED.swap(0, Relaxed),
        SELF_NUMBERED.swap(0, Relaxed),
        SKIPPED_BY_RENDER.swap(0, Relaxed),
        SKIPPED_BY_SUBMIT.swap(0, Relaxed),
        NVAPI_REFUSALS.swap(0, Relaxed),
    );
    let timed = TIMED.swap(0, Relaxed);
    let total_us = TIMED_TOTAL_US.swap(0, Relaxed);
    let max_us = TIMED_MAX_US.swap(0, Relaxed);
    let report = if driver { driver_report() } else { None };
    tracing::debug!(
        "Reflex latency since the last line: from a tick's start to its frame's present {:.1} ms on average, {:.1} ms \
         the longest ({} presents); the driver's report: {}",
        total_us as f64 / 1e3 / timed.max(1) as f64,
        max_us as f64 / 1e3,
        timed,
        match report {
            Some(r) if r.frames > 0 => format!(
                "{} frames, simulation to present {:.1} ms, simulation to the card's end {:.1} ms, card active {:.1} ms, \
                 frame generation {:.2} ms",
                r.frames, r.to_present_ms, r.to_card_end_ms, r.card_active_ms, r.generated_ms
            ),
            Some(_) => "no frame".to_owned(),
            None => "none on this way".to_owned(),
        },
    );
}

#[cfg(test)]
#[test]
fn overlay_adapter_reflex_does_not_label_xell() {
    assert!(!reflex_backend(false, true));
    assert!(!reflex_backend(false, false));
    assert!(!reflex_backend(true, true));
    assert!(reflex_backend(true, false));
}
