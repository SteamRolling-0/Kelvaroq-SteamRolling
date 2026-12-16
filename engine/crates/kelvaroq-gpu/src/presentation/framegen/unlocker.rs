// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};

pub const VERSION: &str = "1.7.3";

pub const MOST_GENERATED: u32 = 5;

static SETTING: AtomicU8 = AtomicU8::new(0);

pub fn set_setting(on: Option<bool>) {
    SETTING.store(
        match on {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        Relaxed,
    );
}

pub fn setting() -> bool {
    SETTING.load(Relaxed) != 2
}

pub fn setting_given() -> Option<bool> {
    match SETTING.load(Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub loaded: bool,
    pub reason_id: &'static str,
    pub reason: String,
    pub tier: &'static str,
}

static OUTCOME: OnceLock<Outcome> = OnceLock::new();

pub fn set_outcome(outcome: Outcome) {
    let _ = OUTCOME.set(outcome);
}

pub fn outcome() -> Option<&'static Outcome> {
    OUTCOME.get()
}

pub fn loaded() -> bool {
    OUTCOME.get().is_some_and(|o| o.loaded)
}

pub fn ceiling() -> u32 {
    match OUTCOME.get() {
        Some(o) if o.loaded && o.tier == "rtx40" => MOST_GENERATED,
        _ => 0,
    }
}

pub fn lifted(ngx: u32) -> u32 {
    ngx.max(ceiling())
}

pub fn lifts(ngx: u32) -> bool {
    ceiling() > ngx
}

pub fn family() -> &'static str {
    super::offer::tier().word()
}

pub fn report_line() -> String {
    let unlocker = match OUTCOME.get() {
        Some(o) if o.loaded => format!("loaded: MFG Unlocker {VERSION} (unofficial) on this {} ({})", o.tier, o.reason_id),
        Some(o) => format!("not loaded ({}): {}", o.reason_id, o.reason),
        None => "not decided (the run stopped before NGX was made ready)".to_owned(),
    };
    match route() {
        Some(r) if r.state != RouteState::Off => format!("{unlocker}; {}", r.line()),
        _ => unlocker,
    }
}

static ROUTE_SETTING: AtomicU8 = AtomicU8::new(0);

pub fn set_route_setting(on: Option<bool>) {
    ROUTE_SETTING.store(
        match on {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        },
        Relaxed,
    );
}

pub fn route_setting() -> bool {
    route_setting_of(ROUTE_SETTING.load(Relaxed), route_default())
}

fn route_setting_of(setting: u8, default: bool) -> bool {
    match setting {
        1 => true,
        2 => false,
        _ => default,
    }
}

pub fn route_default() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| route_mfg_by(std::env::var("KELVAROQ_DLSS_ROUTE_DEFAULT").ok().as_deref()))
}

pub fn route_fallback() -> Option<&'static str> {
    static CAUSE: OnceLock<Option<&'static str>> = OnceLock::new();
    *CAUSE.get_or_init(|| fallback_of(std::env::var("KELVAROQ_DLSS_ROUTE_FALLBACK").ok().as_deref()))
}

fn fallback_of(value: Option<&str>) -> Option<&'static str> {
    match value.map(str::trim) {
        Some("before_world") => Some("before_world"),
        Some("entering_world") => Some("entering_world"),
        _ => None,
    }
}

pub const ROUTE_MOST: u32 = 3;

pub const ROUTE_MOST_BEFORE: u32 = 1;

pub fn route_mfg() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| route_mfg_by(std::env::var("KELVAROQ_DLSS_ROUTE_MFG").ok().as_deref()))
}

fn route_mfg_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub fn route_ceiling() -> u32 {
    if route_mfg() { ROUTE_MOST } else { ROUTE_MOST_BEFORE }
}

static ROUTE_SAID: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_route_said(most: u32) -> bool {
    most != 0 && ROUTE_SAID.swap(most, Relaxed) != most
}

pub fn route_said() -> Option<u32> {
    Some(ROUTE_SAID.load(Relaxed)).filter(|&n| n != 0)
}

pub fn route_most() -> u32 {
    route_most_of(route_ceiling(), route_said())
}

fn route_most_of(ceiling: u32, said: Option<u32>) -> u32 {
    said.unwrap_or(ceiling).min(ceiling).max(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteState {
    Off,
    Taken,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub state: RouteState,
    pub reason_id: &'static str,
    pub reason: String,
    pub tier: &'static str,
    pub sl_result: Option<i32>,
    pub step: Option<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    NoInterposer,
    Signature,
    Load,
    SlInit,
    Adapter,
    SupportedDlssg,
    SupportedReflex,
    SupportedPcl,
    SetDevice,
    DeviceProxy,
    NativeQueue,
    SwapChain,
}

impl Step {
    pub const ALL: [Step; 12] = [
        Step::NoInterposer,
        Step::Signature,
        Step::Load,
        Step::SlInit,
        Step::Adapter,
        Step::SupportedDlssg,
        Step::SupportedReflex,
        Step::SupportedPcl,
        Step::SetDevice,
        Step::DeviceProxy,
        Step::NativeQueue,
        Step::SwapChain,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Step::NoInterposer => "no_interposer",
            Step::Signature => "signature",
            Step::Load => "load",
            Step::SlInit => "slinit",
            Step::Adapter => "adapter",
            Step::SupportedDlssg => "supported_dlssg",
            Step::SupportedReflex => "supported_reflex",
            Step::SupportedPcl => "supported_pcl",
            Step::SetDevice => "set_device",
            Step::DeviceProxy => "device_proxy",
            Step::NativeQueue => "native_queue",
            Step::SwapChain => "swap_chain",
        }
    }

    pub fn files(self) -> bool {
        matches!(self, Step::NoInterposer | Step::Signature | Step::Load)
    }
}

pub fn drives_no_display(adapters: &[([u8; 8], u32)], device: [u8; 8]) -> bool {
    let own = adapters.iter().find(|(luid, _)| *luid == device).map(|&(_, outputs)| outputs);
    own == Some(0) && adapters.iter().any(|&(luid, outputs)| luid != device && outputs > 0)
}

static DISPLAY_ELSEWHERE: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set_display_elsewhere(elsewhere: bool) {
    DISPLAY_ELSEWHERE.store(if elsewhere { 2 } else { 1 }, Relaxed);
}

pub fn display_elsewhere() -> Option<bool> {
    match DISPLAY_ELSEWHERE.load(Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

pub const SL_RESULTS: std::ops::RangeInclusive<i32> = 1..=39;

fn streamline_code(reason_id: &str, code: Option<i32>) -> Option<i32> {
    code.filter(|c| {
        SL_RESULTS.contains(c) && matches!(reason_id, "streamline_refused" | "streamline_gave_up")
    })
}

impl Route {
    pub fn streamline_code(&self) -> Option<i32> {
        if self.state != RouteState::Failed {
            return None;
        }
        streamline_code(self.reason_id, self.sl_result)
    }

    pub fn step_word(&self) -> Option<&'static str> {
        self.refused_at().map(Step::word)
    }

    pub fn refused_at(&self) -> Option<Step> {
        self.step.filter(|_| self.state == RouteState::Failed && self.reason_id == "streamline_refused")
    }

    pub fn line(&self) -> String {
        match self.state {
            RouteState::Off => format!("DLSS frame generation on an RTX 20 or 30: off ({}): {}", self.reason_id, self.reason),
            RouteState::Taken => format!(
                "DLSS frame generation on an RTX 20 or 30 (unofficial, experimental): taken on this {} ({}), through \
                 Streamline, up to {}x within what Streamline says of the card (KELVAROQ_DLSS_ROUTE_MFG)",
                self.tier,
                self.reason_id,
                route_ceiling() + 1
            ),
            RouteState::Failed => match self.step_word() {
                Some(step) => format!(
                    "DLSS frame generation on an RTX 20 or 30: let go for this run ({}, at {step}): {}",
                    self.reason_id, self.reason
                ),
                None => {
                    format!("DLSS frame generation on an RTX 20 or 30: let go for this run ({}): {}", self.reason_id, self.reason)
                }
            },
        }
    }
}

static ROUTE: Mutex<Option<Route>> = Mutex::new(None);

static ROUTE_STATE: AtomicU8 = AtomicU8::new(0);

fn state_number(state: RouteState) -> u8 {
    match state {
        RouteState::Off => 0,
        RouteState::Taken => 1,
        RouteState::Failed => 2,
    }
}

fn route_held() -> std::sync::MutexGuard<'static, Option<Route>> {
    ROUTE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_route(route: Route) {
    tracing::info!("{}", route.line());
    ROUTE_STATE.store(state_number(route.state), Relaxed);
    *route_held() = Some(route);
}

pub fn route_state() -> RouteState {
    match ROUTE_STATE.load(Relaxed) {
        1 => RouteState::Taken,
        2 => RouteState::Failed,
        _ => RouteState::Off,
    }
}

pub fn route() -> Option<Route> {
    route_held().clone()
}

pub fn route_taken() -> bool {
    route_state() == RouteState::Taken
}

pub fn route_failed(reason_id: &'static str, reason: String, sl_result: Option<i32>) {
    fail(reason_id, reason, sl_result, None);
}

pub fn route_refused(step: Step, reason: String, sl_result: Option<i32>) {
    fail("streamline_refused", reason, sl_result, Some(step));
}

fn fail(reason_id: &'static str, reason: String, sl_result: Option<i32>, step: Option<Step>) {
    let mut held = route_held();
    let Some(route) = held.as_mut().filter(|r| r.state == RouteState::Taken) else { return };
    route.state = RouteState::Failed;
    route.reason_id = reason_id;
    route.reason = reason;
    route.sl_result = streamline_code(reason_id, sl_result);
    route.step = step;
    ROUTE_STATE.store(state_number(RouteState::Failed), Relaxed);
    tracing::warn!("{}; FSR frame generation stays offered", route.line());
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub driver: Option<(String, String)>,
    pub windows: Option<(String, String)>,
}

static NEEDS: OnceLock<Needs> = OnceLock::new();

pub(crate) fn set_streamline_needs(needs: Needs) {
    let _ = NEEDS.set(needs);
}

pub fn streamline_needs() -> Option<&'static Needs> {
    NEEDS.get()
}

pub fn route_let_go(reason_id: &'static str, why: String) {
    super::streamline::let_go(reason_id, why);
}

pub fn host_device_made() -> bool {
    crate::host::made().is_some()
}

pub fn family_before_device() -> &'static str {
    super::offer::tier_before_device().word()
}
