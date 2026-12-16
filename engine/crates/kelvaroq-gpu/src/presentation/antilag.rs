// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod rules;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Instant;

use windows::Win32::Graphics::Dxgi::IDXGIObject;
use windows::core::Interface;

pub use rules::State;
use rules::{AMD, Session};

unsafe extern "C" {
    fn kv_antilag_init(device: *mut c_void) -> i32;
    fn kv_antilag_exit();
    fn kv_antilag_input(enabled: bool) -> i32;
    fn kv_antilag_rendered() -> i32;
    fn kv_antilag_picture(generated: bool) -> i32;
    fn kv_antilag_proxy(chain: *mut c_void, enabled: bool) -> i32;
}

enum Route {
    Other,
    Bypassed,
    Unavailable(String),
    Ready,
}

static ROUTE: OnceLock<Route> = OnceLock::new();
static SESSION: Session = Session::new();
static ASKED: AtomicBool = AtomicBool::new(true);
static INPUT: Mutex<()> = Mutex::new(());
static LIVE: RwLock<bool> = RwLock::new(true);
static ATTACHED: AtomicBool = AtomicBool::new(false);
static UPDATES: AtomicU64 = AtomicU64::new(0);
static ENDS: AtomicU64 = AtomicU64::new(0);
static PICTURES: AtomicU64 = AtomicU64::new(0);
static GENERATED: AtomicU64 = AtomicU64::new(0);
static PROXIES: AtomicU64 = AtomicU64::new(0);
static LAST_ERROR: AtomicI32 = AtomicI32::new(0);
static DELAY_US: AtomicU64 = AtomicU64::new(0);
static DELAY_MAX_US: AtomicU64 = AtomicU64::new(0);

pub fn reporting() -> bool {
    static SHOW: OnceLock<bool> = OnceLock::new();
    *SHOW.get_or_init(|| std::env::var("KELVAROQ_ANTILAG2_STATUS").as_deref() != Ok("0"))
}

pub(crate) fn same_queue() -> bool {
    static COMPAT: OnceLock<bool> = OnceLock::new();
    *COMPAT.get_or_init(|| {
        let on = rules::opt_in(std::env::var("KELVAROQ_AMD_PRESENT_COMPAT").ok().as_deref());
        rules::compatible(on, crate::host::vendor)
    })
}

fn route() -> Option<&'static Route> {
    let host = crate::host::made()?;
    Some(ROUTE.get_or_init(|| {
        let armed = super::low_latency::anti_lag_armed();
        let enabled = armed.is_ok();
        let route = select(crate::host::vendor(), enabled, || {
            let code = unsafe { kv_antilag_init(host.device.as_raw()) };
            LAST_ERROR.store(code, Relaxed);
            code
        });
        if !matches!(route, Route::Other) {
            tracing::info!(
                enabled,
                unarmed = ?armed.err(),
                same_queue = same_queue(),
                "AMD Anti-Lag 2: SDK policy"
            );
        }
        route
    }))
}

fn select(vendor: u32, enabled: bool, initialize: impl FnOnce() -> i32) -> Route {
    if vendor != AMD {
        return Route::Other;
    }
    if !enabled {
        return Route::Bypassed;
    }
    match initialize() {
        0 => Route::Ready,
        code => {
            tracing::warn!(code, "AMD Anti-Lag 2: SDK initialization failed");
            Route::Unavailable(format!("AMD Anti-Lag 2 initialization failed ({code:#x})"))
        }
    }
}

pub fn set(on: bool) {
    ASKED.store(on, Relaxed);
}

pub fn asked() -> bool {
    asked_by(allowed(), super::low_latency::one_row(), super::reflex::requested())
}

fn asked_by(allowed: bool, one_row: bool, level: super::reflex::Mode) -> bool {
    allowed && (!one_row || level != super::reflex::Mode::Off)
}

pub fn allowed() -> bool {
    ASKED.load(Relaxed)
}

pub fn unarmed() -> Option<super::low_latency::Unarmed> {
    match route()? {
        Route::Bypassed => super::low_latency::anti_lag_armed().err(),
        _ => None,
    }
}

pub fn unavailable() -> Option<&'static str> {
    match route()? {
        Route::Other => Some("the card is not AMD's"),
        Route::Unavailable(why) => Some(why),
        Route::Bypassed | Route::Ready => None,
    }
}

pub fn state() -> Option<State> {
    sample(route()?)
}

fn sample(route: &Route) -> Option<State> {
    match route {
        Route::Other => None,
        Route::Bypassed => Some(State::Bypassed),
        Route::Unavailable(_) => Some(State::Unavailable),
        Route::Ready => Some(SESSION.state()),
    }
}

pub fn in_effect() -> Option<bool> {
    accepted(state()?)
}

pub(crate) fn last_accepted() -> Option<bool> {
    accepted(sample(ROUTE.get()?)?)
}

fn accepted(state: State) -> Option<bool> {
    match state {
        State::On => Some(true),
        State::Off | State::Paused | State::Bypassed => Some(false),
        State::Pending | State::Failed | State::Unavailable => None,
    }
}

fn launcher_mode(wanted: bool, accepted: bool) -> &'static str {
    if wanted && accepted { "on" } else { "off" }
}

fn record(result: Result<(), i32>, operation: &'static str) {
    if let Err(code) = result {
        LAST_ERROR.store(code, Relaxed);
        tracing::warn!(
            code,
            operation,
            "AMD Anti-Lag 2: SDK suspended for this run"
        );
    }
}

thread_local! {
    static INPUT_SLEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn take_input_sleep() -> bool {
    INPUT_SLEEP.take()
}

pub fn before_input() {
    if !matches!(route(), Some(Route::Ready)) {
        return;
    }
    let Ok(_input) = INPUT.try_lock() else { return };
    let Ok(live) = LIVE.try_read() else { return };
    if !*live {
        return;
    }
    let xell = super::framegen::xefg::live() || super::reflex::sleeps_through_xell();
    let before = SESSION.state();
    let result = SESSION.input(asked(), xell, |enabled| {
        INPUT_SLEEP.set(enabled);
        let _zone = kelvaroq_tracy::zone!("Anti-Lag 2: input");
        let start = Instant::now();
        let code = unsafe { kv_antilag_input(enabled) };
        let us = start.elapsed().as_micros() as u64;
        if enabled && code == 0 {
            UPDATES.fetch_add(1, Relaxed);
            DELAY_US.fetch_add(us, Relaxed);
            DELAY_MAX_US.fetch_max(us, Relaxed);
        }
        code
    });
    record(result, "Update");
    let now = SESSION.state();
    if now != before {
        if std::env::var("KELVAROQ_ANTILAG_WARNING")
            .ok()
            .is_none_or(|v| v.trim() != "0")
        {
            super::splash::launcher_state("anti-lag", launcher_mode(asked(), now == State::On));
        }
        tracing::info!(state = now.word(), "AMD Anti-Lag 2");
    }
}

#[test]
fn input_sleep_is_consumed_by_one_tick_on_its_thread() {
    INPUT_SLEEP.set(true);
    assert!(!std::thread::spawn(take_input_sleep).join().unwrap());
    assert!(take_input_sleep());
    assert!(!take_input_sleep());
}

fn end() -> i32 {
    ENDS.fetch_add(1, Relaxed);
    unsafe { kv_antilag_rendered() }
}

pub(crate) fn frame_rendered() {
    if SESSION.state() == State::On
        && let Ok(live) = LIVE.try_read()
        && *live
    {
        record(SESSION.signal(end), "MarkEndOfFrameRendering");
    }
}

pub(crate) fn frame_type(generated: bool) {
    if SESSION.state() == State::On
        && let Ok(live) = LIVE.try_read()
        && *live
    {
        let result = SESSION.signal(|| {
            PICTURES.fetch_add(1, Relaxed);
            if generated {
                GENERATED.fetch_add(1, Relaxed);
            }
            unsafe { kv_antilag_picture(generated) }
        });
        record(result, "SetFrameGenFrameType");
    }
}

pub(crate) fn proxy_pending() -> bool {
    needs_proxy(SESSION.state(), ATTACHED.load(Relaxed))
}

fn needs_proxy(state: State, attached: bool) -> bool {
    attached || state == State::On
}

pub(crate) fn give_to_swap_chain(chain: &IDXGIObject, generating: bool) {
    if !ATTACHED.load(Relaxed) && (!generating || SESSION.state() != State::On) {
        return;
    }
    let Ok(live) = LIVE.try_read() else { return };
    if !*live {
        return;
    }
    let result = SESSION.proxy(generating, end, |enabled| {
        let code = unsafe { kv_antilag_proxy(chain.as_raw(), enabled) };
        ATTACHED.store(enabled && code == 0, Relaxed);
        if enabled && code == 0 {
            PROXIES.fetch_add(1, Relaxed);
        }
        code
    });
    record(result, "FSR swap chain");
}

pub(crate) fn shutdown() {
    if !matches!(ROUTE.get(), Some(Route::Ready)) || super::framegen::fsrswap::taken() {
        return;
    }
    if let Ok(mut live) = LIVE.try_write()
        && *live
    {
        *live = false;
        unsafe { kv_antilag_exit() };
    }
}

pub(crate) fn diagnostic() -> Option<String> {
    let state = sample(ROUTE.get()?)?;
    Some(format!(
        "Anti-Lag 2 SDK {} updates={} ends={} pictures={} generated={} proxy={} error={:#x}",
        state.word(),
        UPDATES.load(Relaxed),
        ENDS.load(Relaxed),
        PICTURES.load(Relaxed),
        GENERATED.load(Relaxed),
        PROXIES.load(Relaxed),
        LAST_ERROR.load(Relaxed)
    ))
}

pub(crate) fn line() {
    if SESSION.state() == State::On {
        tracing::debug!(
            delay_us = DELAY_US.swap(0, Relaxed),
            longest_us = DELAY_MAX_US.swap(0, Relaxed),
            "{}",
            diagnostic().unwrap_or_default()
        );
    }
}

#[test]
fn the_reflex_level_drives_anti_lag_on_the_one_row() {
    use super::reflex::Mode;
    assert!(asked_by(true, true, Mode::On) && asked_by(true, true, Mode::Boost));
    assert!(!asked_by(true, true, Mode::Off));
    assert!(!asked_by(false, true, Mode::On));
    assert!(asked_by(true, false, Mode::Off));
    assert!(!asked_by(false, false, Mode::On));
}

#[test]
fn anti_lag_warning_requires_the_driver_to_accept_the_enabled_mode() {
    assert_eq!(launcher_mode(true, true), "on");
    assert_eq!(launcher_mode(true, false), "off");
    assert_eq!(launcher_mode(false, true), "off");
    assert_eq!(launcher_mode(false, false), "off");
}
