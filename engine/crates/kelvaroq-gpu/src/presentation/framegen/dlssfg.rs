// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES, ID3D12CommandAllocator, ID3D12Fence,
    ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT};
use windows::core::Interface;

use crate::presentation::display::Layout;
use crate::overlay::bench::drain::{self, Work};
use crate::presentation::keep_alive::By;
use crate::presentation::upscale::dlss::{Map, Params, succeeded};
use crate::host::{Host, HostList, SwapChain, transition};
use crate::host::queue_lock::graphics::Turn;
use crate::device::object::This;
use crate::presentation::framegen::absence::{self, GiveUp, Refused, Why, refused};

mod camera;
mod card_pace;
mod frame_hold;
mod planes;
mod replacement;

use camera::{View, single};

pub(crate) use frame_hold::append_present_history;

const NGX_FEATURE_FRAME_GENERATION: i32 = 11;

const MOST_GENERATED: u32 = 7;

pub const DYNAMIC: u32 = 255;

const DEFAULT_REFRESH: u32 = 120;

const DYNAMIC_HOLD: u32 = 30;

const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

const PICTURE_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);

const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

const FAILURES_TO_GIVE_UP: u32 = 8;

const FSR_MOST: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    Dlss,
    Fsr,
    Xess,
}

impl Generator {
    pub const BOTH: [Generator; 2] = [Generator::Dlss, Generator::Fsr];

    fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
            Generator::Xess => "XeSS",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Generator::Dlss => "dlss",
            Generator::Fsr => "fsr",
            Generator::Xess => "xess",
        }
    }
}

static ASKED: AtomicU32 = AtomicU32::new(0);

static NGX_MOST: AtomicU32 = AtomicU32::new(0);

static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

static OFFERED: [OnceLock<Result<u32, Refused>>; 2] = [OnceLock::new(), OnceLock::new()];

static FSR_VERSIONS: OnceLock<Vec<crate::presentation::upscale::ffx::Offered>> = OnceLock::new();
static FSR_RUNS: Mutex<Option<crate::presentation::upscale::ffx::Offered>> = Mutex::new(None);

static GAVE_UP: [OnceLock<Refused>; 2] = [OnceLock::new(), OnceLock::new()];

const NO_UPSCALER: &str =
    "the layer does not answer the title's upscaler, and the frame's depth and motion vectors come from its dispatch";

const NO_CAMERA_HOOK: &str = "no hook for this build (the title's viewport records): no camera";

const HAGS_OFF_TEXT: &str = "hardware-accelerated GPU scheduling (HAGS) is off, and DLSS frame generation needs it: turn \
                             it on in Windows' settings (System, Display, Graphics, default graphics settings) and \
                             restart the PC; FSR frame generation does without it";
const HAGS_UNSUPPORTED_TEXT: &str = "this Windows or graphics driver has no hardware-accelerated GPU scheduling (HAGS), \
                                     which DLSS frame generation needs (Windows 10 2004 or newer and a WDDM 2.7 \
                                     driver); FSR frame generation does without it";

static HAGS_OFF: AtomicBool = AtomicBool::new(false);

pub fn why_not(generator: Generator) -> Option<Why> {
    if generator == Generator::Xess {
        return None;
    }
    let route = route_refusal(generator).map(|_| match generator {
        Generator::Dlss => Why {
            sl_result: crate::presentation::framegen::unlocker::route()
                .and_then(|r| r.streamline_code()),
            ..Why::of("route_failed")
        },
        Generator::Fsr | Generator::Xess => Why::of("route_blocks_fsr"),
    });
    absence::reason_of(
        generator == Generator::Dlss && HAGS_OFF.load(Relaxed),
        GAVE_UP[generator.index()].get().map(|r| r.why),
        route,
        OFFERED[generator.index()]
            .get()
            .map(|found| found.as_ref().map(|_| ()).map_err(|r| r.why)),
    )
}

fn can(generator: Generator) -> bool {
    generator != Generator::Xess
        && GAVE_UP[generator.index()].get().is_none()
        && route_refusal(generator).is_none()
        && matches!(OFFERED[generator.index()].get(), Some(Ok(_)))
}

fn route_refusal(generator: Generator) -> Option<String> {
    use crate::presentation::framegen::unlocker::{self, RouteState};
    match (generator, unlocker::route_state()) {
        (Generator::Dlss, RouteState::Failed) => Some(format!(
            "DLSS frame generation on an RTX 20 or 30 was let go for this run: {}",
            unlocker::route().map_or_else(String::new, |r| r.reason)
        )),
        (Generator::Fsr, RouteState::Taken)
            if crate::presentation::framegen::streamline::handed() || crate::presentation::framegen::streamline::live() =>
        {
            Some(
                "FSR frame generation does not run while DLSS frame generation on an RTX 20 or 30 is on (Streamline \
                 presents the pictures): turn that off for the next start"
                    .to_owned(),
            )
        }
        _ => None,
    }
}

pub fn offered_by(generator: Generator) -> Result<u32, String> {
    if generator == Generator::Xess {
        return Err(XESS_NOT_HERE.to_owned());
    }
    if let Some(gave_up) = GAVE_UP[generator.index()].get() {
        return Err(format!(
            "given up for the rest of the run: {}",
            gave_up.text
        ));
    }
    if let Some(why) = route_refusal(generator) {
        return Err(why);
    }
    match OFFERED[generator.index()].get() {
        Some(Ok(found)) => Ok(offer_now(generator, *found)),
        Some(Err(refused)) => Err(refused.text.clone()),
        None => Err(if crate::presentation::upscale::dlss::native_at_start() {
            NATIVE_AT_START
        } else {
            NO_UPSCALER
        }
        .to_owned()),
    }
}

fn offer_now(generator: Generator, found: u32) -> u32 {
    if generator == Generator::Dlss && crate::presentation::framegen::streamline::handed() {
        crate::presentation::framegen::unlocker::route_most()
    } else {
        found
    }
}

const NATIVE_AT_START: &str = "the upscaler was off at the start and frame generation was not asked for: frame \
                               generation asked for now is taken at the next start, where DLSS Quality (the title's \
                               own render size) answers the title's upscaler for its depth and motion vectors";

const XESS_NOT_HERE: &str = "XeSS frame generation runs behind its own swap chain, not the layer's";

pub fn prepared() -> bool {
    OFFERED.iter().all(|found| found.get().is_some())
}

pub fn engine_choice() -> Option<Generator> {
    Generator::BOTH.into_iter().find(|&g| can(g))
}

fn chosen() -> Generator {
    let asked = ASKED_GENERATOR.load(Relaxed);
    let rtx2030 = asked == 1
        && crate::host::host().is_some()
        && matches!(super::offer::tier().word(), "rtx20" | "rtx30");
    let chosen = chosen_of(asked, can(Generator::Dlss), can(Generator::Fsr), rtx2030 && fsr_in_place());
    if asked == 1 && chosen == Generator::Fsr {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(
                "frame generation: DLSS asked, which NVIDIA offers on no RTX 20 or 30 and the unofficial route does \
                 not give in this run: FSR generates in its place (KELVAROQ_FG_RTX2030_FSR=0 keeps DLSS's choice)"
            )
        });
    }
    chosen
}

fn chosen_of(asked: u32, dlss: bool, fsr: bool, in_place: bool) -> Generator {
    match asked {
        1 if in_place && !dlss && fsr => Generator::Fsr,
        1 => Generator::Dlss,
        2 => Generator::Fsr,
        _ if !dlss && fsr => Generator::Fsr,
        _ => Generator::Dlss,
    }
}

fn fsr_in_place() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| fsr_in_place_by(std::env::var("KELVAROQ_FG_RTX2030_FSR").ok().as_deref()))
}

fn fsr_in_place_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator).map(|most| (generator, most)).map_err(|why| {
        if ASKED_GENERATOR.load(Relaxed) == 0 {
            let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
            format!("DLSS: {why}; FSR: {fsr}")
        } else {
            format!("{}: {why}", generator.name())
        }
    })
}

pub fn ask(count: u32) -> u32 {
    ASKED.store(if count == DYNAMIC { DYNAMIC } else { count.min(MOST_GENERATED) }, Relaxed);
    if count == 0 {
        crate::presentation::framegen::automatic::let_go();
    }
    wanted_of(asked()).1
}

pub fn requested() -> bool {
    asked() != 0
}

pub fn will_generate() -> bool {
    wanted_of(asked()).1 > 0
}

pub fn dynamic() -> bool {
    ASKED.load(Relaxed) == DYNAMIC
}

pub fn ngx_most() -> u32 {
    NGX_MOST.load(Relaxed)
}

pub fn ask_generator(which: Option<u32>) {
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1 | 2)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

pub fn status() -> String {
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    if crate::presentation::framegen::automatic::holding() {
        return format!(
            "Suspended by the automatic mode: the title's own rate stays under {:.0} fps; asked again at {:.0} fps or \
             more with room on the card.",
            crate::presentation::framegen::automatic::SUSPEND_UNDER_FPS,
            crate::presentation::framegen::automatic::REARM_FROM_FPS
        );
    }
    use crate::presentation::upscale::dlss;
    if !prepared() && dlss::native_at_start() {
        return "Taken at the next start: with the upscaler off, DLSS Quality (the title's own render size, two thirds) \
                then answers the title's upscaler, whose pass gives frame generation the frame's depth and motion vectors."
            .to_owned();
    }
    if crate::presentation::framegen::xefg::asked() && dlss::on() {
        return crate::presentation::framegen::xefg::status();
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return format!("Not there: {why}."),
    };
    if !dlss::on() {
        return if dlss::asks_for_frame_generation() {
            "Upscaler off: DLSS Quality (the title's own render size, else FSR) answers the title's upscaler for frame \
             generation's depth and motion vectors, from the title's frame reset."
                .to_owned()
        } else {
            "Needs the layer's upscaler (DLSS or FSR) on.".to_owned()
        };
    }
    if generator == Generator::Fsr && crate::presentation::framegen::fsrswap::taken() {
        return crate::presentation::framegen::fsrswap::status(&fsr_version());
    }
    let dynamic = asked == DYNAMIC;
    let ceiling = if dynamic { most } else { asked.min(most) };
    let count = generated_each();
    let by = match generator {
        Generator::Dlss | Generator::Xess => String::new(),
        Generator::Fsr => format!(", by {}", fsr_version()),
    };
    let mut said = if (running(), CEILING.load(Relaxed), DYNAMIC_RUNNING.load(Relaxed)) != (Some(generator), ceiling, dynamic) {
        format!("{}: taken at the title's next present.", generator.name())
    } else if dynamic {
        format!("{} generates {count} to each frame ({}x; dynamic, up to {}x){by}.", generator.name(), count + 1, ceiling + 1)
    } else {
        format!("{} generates {count} to each frame ({}x){by}.", generator.name(), count + 1)
    };
    if !dynamic && asked > most {
        said.push_str(&format!(" Its most is {}x.", most + 1));
    }
    if dlss::for_frame_generation() {
        said.push_str(if dlss::upscaler() == dlss::FSR {
            " Upscaler off: FSR Quality, at the title's own render size, for its inputs."
        } else {
            " Upscaler off: DLSS Quality, at the title's own render size, for its inputs."
        });
    }
    said
}

fn fsr_version() -> String {
    fsr_served().map_or_else(
        || "?".to_owned(),
        |s| format!("{}{}", s.version, if s.running { "" } else { " (offered)" }),
    )
}

pub fn fsr_served() -> Option<crate::presentation::upscale::ffx::Served> {
    if let Some(running) = held(&FSR_RUNS).as_ref() {
        return Some(running.served(true));
    }
    FSR_VERSIONS.get().and_then(|v| crate::presentation::upscale::ffx::selected(v)).map(|o| o.served(false))
}

pub fn fsr_versions() -> Vec<String> {
    FSR_VERSIONS.get().map(|v| v.iter().map(|o| o.name.clone()).collect()).unwrap_or_default()
}

fn asked() -> u32 {
    ASKED.load(Relaxed)
}

pub(super) fn request() -> (&'static str, u32) {
    let provider = if super::xefg::asked() {
        "xess"
    } else {
        match ASKED_GENERATOR.load(Relaxed) {
            1 => "dlss",
            2 => "fsr",
            _ => "auto",
        }
    };
    (provider, asked())
}

fn asked_now() -> u32 {
    if crate::presentation::framegen::automatic::holding() { 0 } else { asked() }
}

pub(crate) fn asked_for_streamline() -> (Generator, u32) {
    let count = match asked_now() {
        DYNAMIC => match wanted() {
            (_, most, true) if most > 0 => most,
            _ => MOST_GENERATED,
        },
        count => count,
    };
    (chosen(), count)
}

pub(crate) fn fsr_asked() -> bool {
    chosen() == Generator::Fsr && can(Generator::Fsr) && asked_now() > 0
}

pub(crate) fn generated_by_swap_chain(each: u32) {
    GENERATED_EACH.store(each, Relaxed);
    RUNNING.store(if each > 0 { Generator::Fsr.index() as u32 + 1 } else { 0 }, Relaxed);
}

pub(crate) fn report_start(upscaling: bool) {
    let count = asked();
    if count == 0 {
        return;
    }
    match offered() {
        Err(why) => tracing::warn!("graphics: frame_generation not applied: {why}"),
        Ok(_) if !upscaling => {
            tracing::warn!("graphics: frame_generation not applied: needs DLSS or FSR to answer the title's upscaler")
        }
        Ok((generator, most)) if count != DYNAMIC && count > most => {
            tracing::warn!("graphics: frame_generation={}x not applied: {} supports up to {}x",
                count + 1, generator.name(), most + 1);
        }
        _ => {}
    }
}

fn wanted() -> (Generator, u32, bool) {
    wanted_of(asked_now())
}

fn wanted_of(asked: u32) -> (Generator, u32, bool) {
    let generator = chosen();
    let asked = if generator == Generator::Fsr && crate::presentation::framegen::fsrswap::taken() { 0 } else { asked };
    match OFFERED[generator.index()].get() {
        Some(Ok(found)) if can(generator) && asked == DYNAMIC => {
            let most = offer_now(generator, *found);
            let route = crate::presentation::framegen::streamline::handed();
            let own = if route { 1 } else { NGX_MOST.load(Relaxed).max(1) };
            let unlocked = generator == Generator::Dlss && (route || crate::presentation::framegen::unlocker::lifts(own));
            (generator, if unlocked { own.min(most) } else { most }, true)
        }
        Some(Ok(found)) if can(generator) => (generator, asked.min(offer_now(generator, *found)), false),
        _ => (generator, 0, false),
    }
}

static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);
static CEILING: AtomicU32 = AtomicU32::new(0);
static DYNAMIC_RUNNING: AtomicBool = AtomicBool::new(false);
static RUNNING: AtomicU32 = AtomicU32::new(0);

pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

static PASSED_THROUGH: AtomicBool = AtomicBool::new(false);

pub(crate) fn pacing_extras() -> u32 {
    let own = CEILING.load(Relaxed) != 0;
    if !requested() || (own && PASSED_THROUGH.load(Relaxed)) {
        return 0;
    }
    let set = generated_each();
    if own || !confirmed_pacing() {
        return set;
    }
    shown_extras(set, crate::presentation::framegen::confirmed::generated_per_frame())
}

fn confirmed_pacing() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("KELVAROQ_FPS_CAP_CONFIRMED")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    });
    *ON
}

fn shown_extras(set: u32, confirmed: Option<f32>) -> u32 {
    confirmed.map_or(set, |mean| (mean.max(0.0).round() as u32).min(set))
}

pub fn running() -> Option<Generator> {
    running_of(RUNNING.load(Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Applied {
    pub generator: Generator,
    pub asked: u32,
    pub most: u32,
    pub set: u32,
    pub confirmed: Option<f32>,
}

pub fn applied() -> Option<Applied> {
    let generator = running()?;
    let asked = asked_now();
    if asked == 0 || asked == DYNAMIC || DYNAMIC_RUNNING.load(Relaxed) {
        return None;
    }
    let most = match generator {
        Generator::Xess => crate::presentation::framegen::xefg::offered().unwrap_or(0),
        g => offered_by(g).unwrap_or(0),
    };
    let behind = generator == Generator::Xess || crate::presentation::framegen::streamline::live();
    Some(Applied {
        generator,
        asked,
        most,
        set: generated_each(),
        confirmed: if behind { crate::presentation::framegen::confirmed::generated_per_frame() } else { None },
    })
}

fn running_of(value: u32) -> Option<Generator> {
    [Generator::Dlss, Generator::Fsr, Generator::Xess].into_iter().find(|g| g.index() as u32 + 1 == value)
}

pub(crate) fn through_xess(each: u32) {
    GENERATED_EACH.store(each, Relaxed);
    RUNNING.store(if each > 0 { Generator::Xess.index() as u32 + 1 } else { 0 }, Relaxed);
}

pub(crate) fn through_route(each: u32) {
    GENERATED_EACH.store(each, Relaxed);
    RUNNING.store(if each > 0 { Generator::Dlss.index() as u32 + 1 } else { 0 }, Relaxed);
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

pub(crate) fn camera_known() -> bool {
    CAMERA_SOURCE.get().is_some()
}

pub(crate) fn camera_now() -> Option<Camera> {
    CAMERA_SOURCE.get().and_then(|read| read())
}

pub fn prepare() -> Vec<String> {
    let mut lines = Vec::new();
    for generator in Generator::BOTH {
        let found = OFFERED[generator.index()]
            .get_or_init(|| match generator {
                Generator::Dlss => available_dlss(),
                Generator::Fsr => available_fsr(),
                Generator::Xess => Err(refused(Why::of("not_asked"), XESS_NOT_HERE)),
            })
            .clone();
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}; \
                 the menu's multipliers it takes: {}",
                most + 1,
                match generator {
                    Generator::Dlss if crate::presentation::framegen::streamline::handed() => format!(
                        "; through Streamline on an RTX 20 or 30 with MFG Unlocker {} (unofficial, experimental), up \
                         to {}x as Streamline says of the card (it said {}; KELVAROQ_DLSS_ROUTE_MFG)",
                        crate::presentation::framegen::unlocker::VERSION,
                        crate::presentation::framegen::unlocker::route_ceiling() + 1,
                        crate::presentation::framegen::unlocker::route_said()
                            .map_or_else(|| "nothing yet".to_owned(), |n| n.to_string())
                    ),
                    Generator::Dlss if crate::presentation::framegen::unlocker::lifts(NGX_MOST.load(Relaxed).max(1)) => format!(
                        "; NGX's DLSSG.MultiFrameCountMax {}, lifted to {} by MFG Unlocker {} (unofficial)",
                        NGX_MOST.load(Relaxed),
                        crate::presentation::framegen::unlocker::ceiling(),
                        crate::presentation::framegen::unlocker::VERSION
                    ),
                    Generator::Dlss => format!("; NGX's DLSSG.MultiFrameCountMax {}", NGX_MOST.load(Relaxed)),
                    Generator::Fsr => format!("; versions {}", fsr_versions().join(", ")),
                    Generator::Xess => String::new(),
                },
                crate::presentation::framegen::offer::Multiplier::ALL
                    .into_iter()
                    .filter(|m| crate::presentation::framegen::offer::accepts(generator, *m).is_ok())
                    .map(|m| m.word())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Err(refused) => format!("frame generation by {name} not there: {}", refused.text),
        });
    }
    let ((generator, start, dynamic), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in the layer's menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            n if dynamic => format!("by {name} at the start, dynamic: 1 to {n} generated to each frame (2x to {}x)", n + 1),
            n if n < asked => format!("by {name} at the start, {n} generated to each frame ({}x; asked {}x)", n + 1, asked + 1),
            n => format!("by {name} at the start, {n} generated to each frame ({}x)", n + 1),
        },
    ));
    lines
}

fn available_dlss() -> Result<u32, Refused> {
    let ngx = crate::presentation::upscale::dlss::ngx().ok_or_else(ngx_not_ready)?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(no_camera_hook());
    }
    if let Some(refused) = hags_refusal(crate::platform::hags()) {
        HAGS_OFF.store(true, Relaxed);
        return Err(refused);
    }
    if crate::presentation::framegen::streamline::handed() {
        return Ok(crate::presentation::framegen::streamline::route_offer());
    }
    let _held = crate::presentation::upscale::dlss::lock();
    let mut caps = std::ptr::null_mut();
    let result = unsafe { (ngx.capability)(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(ngx_no_capabilities(result));
    }
    let map = Map { params: caps, layout: ngx.layout };
    let available = map.get_i32(c"FrameGeneration.Available");
    let old_driver = map.get_i32(c"FrameGeneration.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"FrameGeneration.FeatureInitResult");
    let driver = (map.get_u32(c"FrameGeneration.MinDriverVersionMajor"), map.get_u32(c"FrameGeneration.MinDriverVersionMinor"));
    let most = map.get_u32(c"DLSSG.MultiFrameCountMax");
    NGX_MOST.store(most.unwrap_or(0), Relaxed);
    unsafe { (ngx.destroy)(caps) };
    if let Some(refused) = capability_refusal(old_driver, available, init_result, driver) {
        return Err(refused);
    }
    Ok(crate::presentation::framegen::unlocker::lifted(most.unwrap_or(1)).clamp(1, MOST_GENERATED))
}

fn available_fsr() -> Result<u32, Refused> {
    crate::presentation::upscale::ffx::prepare().map_err(|why| ffx_missing(&why))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(no_camera_hook());
    }
    let versions = crate::presentation::upscale::ffx::versions(crate::presentation::upscale::ffx::CREATE_FRAMEGENERATION);
    if versions.is_empty() {
        return Err(ffx_no_framegen());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

fn ngx_not_ready() -> Refused {
    refused(
        Why::of("ngx_not_ready"),
        "NGX is not ready (DLSS's line says why)",
    )
}

fn no_camera_hook() -> Refused {
    refused(Why::of("no_camera_hook"), NO_CAMERA_HOOK)
}

fn hags_refusal(hags: Option<crate::platform::Hags>) -> Option<Refused> {
    let hags = hags.filter(|h| !h.enabled)?;
    Some(refused(
        Why::of("hags_off"),
        if hags.supported {
            HAGS_OFF_TEXT
        } else {
            HAGS_UNSUPPORTED_TEXT
        },
    ))
}

fn ngx_no_capabilities(result: u32) -> Refused {
    refused(
        Why {
            ngx_result: Some(result),
            ..Why::of("ngx_no_capabilities")
        },
        format!("NGX gave no capability parameters ({result:#x})"),
    )
}

fn capability_refusal(
    old_driver: Option<i32>,
    available: Option<i32>,
    init_result: Option<i32>,
    driver: (Option<u32>, Option<u32>),
) -> Option<Refused> {
    if old_driver.is_some_and(|v| v != 0) {
        return Some(refused(
            Why::of("driver_too_old"),
            format!(
                "frame generation needs a newer driver (at least {:?}.{:?})",
                driver.0, driver.1
            ),
        ));
    }
    if available != Some(1) {
        return Some(refused(
            Why {
                init_result,
                ..Why::of("ngx_unavailable")
            },
            format!(
                "frame generation is not available (FrameGeneration.Available {available:?}, \
                 FeatureInitResult {init_result:?}; the model nvngx_dlssg.dll is looked for in \
                 the model folder KELVAROQ_DLSS_PATH)"
            ),
        ));
    }
    None
}

fn ffx_missing(why: &str) -> Refused {
    refused(
        Why::of("ffx_missing"),
        format!("AMD's FidelityFX runtime is not there: {why}"),
    )
}

fn ffx_no_framegen() -> Refused {
    refused(
        Why::of("ffx_no_framegen"),
        "AMD's FidelityFX runtime offers no frame generation on this card",
    )
}

pub(crate) struct Dispatched {
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub jitter: [f32; 2],
    pub reset: bool,
    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

struct InputCopies {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    made_for: [(u64, u32, i32); 2],
}

struct Inputs {
    copies: Arc<InputCopies>,
    render: [u32; 2],
    vectors_size: [u32; 2],
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    reset: bool,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    camera: Option<Camera>,
    warp_mark: Option<crate::presentation::framewarp::input::Mark>,
}

static COPIES: Mutex<Option<Arc<InputCopies>>> = Mutex::new(None);

type PendingInputs = Vec<(usize, Option<Inputs>)>;
static PENDING: Mutex<PendingInputs> = Mutex::new(Vec::new());
static PENDING_ANY: AtomicBool = AtomicBool::new(false);

static SUBMITTED: Mutex<Option<Inputs>> = Mutex::new(None);

static GENERATED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static PRESENTED: AtomicU64 = AtomicU64::new(0);
static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);
static FAILED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);
static MAKING_AHEAD: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static MADE_WAIT_US: AtomicU64 = AtomicU64::new(0);
static MADE_WAITS: AtomicU64 = AtomicU64::new(0);
static OVERDUE: AtomicU64 = AtomicU64::new(0);

fn made_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_FG_PACE_MADE").is_ok_and(|v| v.trim() == "0");
        tracing::info!(
            on,
            "frame generation pace: each series from when the card has made its first picture (waited 3/4 of a step \
             at most), a generated picture woken past its time by half a step let go (KELVAROQ_FG_PACE_MADE=0: from \
             the title's present, as before)"
        );
        on
    })
}

fn made_start(fence: &ID3D12Fence, value: u64, now: Instant, step: Duration) -> Instant {
    let most = step * 3 / 4;
    loop {
        if unsafe { fence.GetCompletedValue() } >= value || now.elapsed() >= most {
            break;
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    let waited = now.elapsed().min(most);
    MADE_WAIT_US.fetch_add(waited.as_micros() as u64, Relaxed);
    let n = MADE_WAITS.fetch_add(1, Relaxed) + 1;
    if n.is_multiple_of(600) {
        tracing::info!(
            mean_wait_ms = format_args!("{:.2}", MADE_WAIT_US.swap(0, Relaxed) as f64 / 600_000.0),
            overdue = OVERDUE.load(Relaxed),
            "frame generation pace: the mean wait for a series' first picture over the last 600, the generated pictures \
             let go overdue (since the start)"
        );
    }
    now + waited
}

fn series_from(start: Instant, step: Duration, each: u32) -> Vec<Instant> {
    (0..=each).map(|k| start + step * k).collect()
}

static DROPPED: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);
static FEATURES: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

pub(crate) fn texture(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    match unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) } {
        Ok(()) => made.inspect(|t| crate::memory::host_pools::committed(crate::memory::host_pools::Pool::FrameGen, &heap, t)),
        Err(e) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

fn input_copies(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut slot = held(&COPIES);
    if let Some(copies) = slot.as_ref().filter(|c| c.made_for == [depth_key, vectors_key]) {
        return Some(copies.clone());
    }
    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made = Arc::new(InputCopies {
        depth: texture(&like(depth_desc), INPUT_REST)?,
        vectors: texture(&like(vectors_desc), INPUT_REST)?,
        made_for: [depth_key, vectors_key],
    });
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", depth_key.0, depth_key.1, depth_key.2),
        motion_vectors = format_args!("{}x{} format {}", vectors_key.0, vectors_key.1, vectors_key.2),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    *slot = Some(made.clone());
    Some(made)
}

fn takes_inputs() -> bool {
    generated_each() != 0
        || crate::presentation::framegen::streamline::generates()
        || crate::presentation::framegen::xefg::generates()
        || crate::presentation::framegen::fsrswap::generates()
}

pub(crate) fn without_reconstruction(title_list: This) {
    if takes_inputs() {
        pending_inputs(title_list, None);
    }
}

pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    let warp = crate::presentation::framewarp::input::wanted();
    if !takes_inputs() && !warp {
        return;
    }
    let _zone = kelvaroq_tracy::zone!("frame generation: copy the frame's inputs");
    let (Some(depth), Some(vectors)) = (crate::textures::resource::host_resource(d.depth), crate::textures::resource::host_resource(d.vectors)) else {
        return;
    };
    let Some(copies) = input_copies(depth, vectors) else { return };
    let _native = list.list.native_section();
    const COPY_SOURCE: u32 = 0x800;
    crate::submission::list::uses(list, d.depth, COPY_SOURCE);
    crate::submission::list::uses(list, d.vectors, COPY_SOURCE);
    unsafe {
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, depth);
        list.list.CopyResource(&copies.vectors, vectors);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
    }
    list.hold(Box::new(copies.clone()));
    COPIED.fetch_add(1, Relaxed);
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output { d.upscale } else { d.render },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera: CAMERA_SOURCE.get().and_then(|read| read()),
        warp_mark: warp.then(crate::presentation::framewarp::input::mark),
    };
    pending_inputs(title_list, Some(inputs));
}

fn pending_inputs(title_list: This, inputs: Option<Inputs>) {
    let key = title_list as usize;
    let mut pending = held(&PENDING);
    pending.retain(|(k, _)| *k != key);
    if pending.len() >= 8 {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    pending.push((key, inputs));
    PENDING_ANY.store(true, Relaxed);
}

fn submit_inputs(submitted: &mut Option<Inputs>, mut next: Option<Inputs>) {
    if let Some(frame) = &mut next {
        frame.reset |= submitted.as_ref().is_some_and(|earlier| earlier.reset);
    }
    *submitted = next;
}

pub(crate) fn submitted(lists: &[This]) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    for &list in lists {
        if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
            let (_, inputs) = pending.remove(i);
            submit_inputs(&mut held(&SUBMITTED), inputs);
        }
    }
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

pub(crate) struct Handed {
    pub depth: ID3D12Resource,
    pub vectors: ID3D12Resource,
    pub state: u32,
    pub keep: Arc<dyn std::any::Any + Send + Sync>,
    pub depth_size: [u32; 2],
    pub vectors_size: [u32; 2],
    pub view_to_clip: [[f32; 4]; 4],
    pub clip_to_view: [[f32; 4]; 4],
    pub world_to_view: [[f32; 4]; 4],
    pub clip_to_earlier: [[f32; 4]; 4],
    pub earlier_to_clip: [[f32; 4]; 4],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub axes: [[f32; 3]; 4],
    pub near: f32,
    pub far: f32,
    pub fov: f32,
    pub aspect: f32,
    pub reset: bool,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
    pub given_vectors_scale: [f32; 2],
    pub given_planes: [f32; 2],
    pub given_fov: f32,
}

#[derive(Debug)]
pub(crate) enum NoFrame {
    Inputs,
    Camera,
}

static HANDED_EARLIER: Mutex<Option<View>> = Mutex::new(None);

pub(crate) fn handed(anew: bool) -> Result<Handed, NoFrame> {
    let inputs = held(&SUBMITTED).take();
    hand_over(inputs, &mut held(&HANDED_EARLIER), anew)
}

fn hand_over(inputs: Option<Inputs>, earlier: &mut Option<View>, anew: bool) -> Result<Handed, NoFrame> {
    let Some(inputs) = inputs else {
        *earlier = None;
        return Err(NoFrame::Inputs);
    };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        *earlier = None;
        return Err(NoFrame::Camera);
    };
    let Some(motion) = view.motion((*earlier).filter(|_| !anew), inputs.reset) else {
        *earlier = None;
        return Err(NoFrame::Camera);
    };
    *earlier = Some(view);
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    let fraction = |i: usize| scale(inputs.vectors_scale[i]) / inputs.vectors_size[i].max(1) as f32;
    Ok(Handed {
        depth: inputs.copies.depth.clone(),
        vectors: inputs.copies.vectors.clone(),
        state: INPUT_REST.0 as u32,
        keep: inputs.copies.clone(),
        depth_size: inputs.render,
        vectors_size: inputs.vectors_size,
        view_to_clip: single(&view.to_clip),
        clip_to_view: single(&view.from_clip),
        world_to_view: single(&view.from_world),
        clip_to_earlier: motion.to_previous,
        earlier_to_clip: motion.to_current,
        jitter: inputs.jitter,
        vectors_scale: [fraction(0), fraction(1)],
        axes: view.axes(),
        near: view.near,
        far: view.far,
        fov: view.fov,
        aspect: view.aspect,
        reset: motion.reset,
        depth_inverted: inputs.depth_inverted,
        vectors_jittered: inputs.vectors_jittered,
        vectors_at_output: inputs.vectors_at_output,
        given_vectors_scale: inputs.vectors_scale,
        given_planes: inputs.planes,
        given_fov: inputs.fov,
    })
}

pub(crate) struct ForWarp {
    pub(crate) depth: ID3D12Resource,
    pub(crate) keep: Arc<dyn std::any::Any + Send + Sync>,
    pub(crate) depth_size: [u32; 2],
    pub(crate) depth_inverted: bool,
    pub(crate) reset: bool,
    pub(crate) pose: crate::presentation::framewarp::camera::Pose,
    pub(crate) aspect: f32,
    pub(crate) mark: crate::presentation::framewarp::input::Mark,
}

pub(crate) fn take_for_warp() -> Result<ForWarp, NoFrame> {
    let inputs = held(&SUBMITTED).take().ok_or(NoFrame::Inputs)?;
    let view = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)).ok_or(NoFrame::Camera)?;
    let mark = inputs.warp_mark.ok_or(NoFrame::Camera)?;
    let pose = crate::presentation::framewarp::camera::Pose {
        to_world: view.to_world,
        from_world: view.from_world,
        to_clip: view.to_clip,
        fov: f64::from(view.fov),
    };
    Ok(ForWarp {
        depth: inputs.copies.depth.clone(),
        keep: inputs.copies.clone(),
        depth_size: inputs.render,
        depth_inverted: inputs.depth_inverted,
        reset: inputs.reset,
        pose,
        aspect: view.aspect,
        mark,
    })
}

struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

struct Pictures {
    kept: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    made_for: (u32, u32, i32),
    over_for: Vec<(u64, u32, i32)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    generator: Generator,
    picture: (u32, u32, i32),
    render: [u32; 2],
    flags: u32,
}

struct Feature {
    of: Of,
    made_for: Made,
}

enum Ahead {
    Making(Made),
    Cancelled,
    Made(Arc<Feature>),
    Refused(Made),
}

static AHEAD: Mutex<Option<Ahead>> = Mutex::new(None);

fn take_ahead(wanted: Made) -> Result<Arc<Feature>, bool> {
    let mut ahead = held(&AHEAD);
    take_ready(&mut ahead, wanted, replacement::enabled())
}

fn take_ready(ahead: &mut Option<Ahead>, wanted: Made, guarded: bool) -> Result<Arc<Feature>, bool> {
    match ahead.take() {
        Some(Ahead::Made(feature)) if feature.made_for == wanted => Ok(feature),
        Some(Ahead::Cancelled) => {
            *ahead = Some(Ahead::Cancelled);
            Err(true)
        }
        Some(Ahead::Making(made)) if guarded || made == wanted => {
            *ahead = Some(Ahead::Making(made));
            Err(true)
        }
        Some(Ahead::Refused(made)) if made == wanted => {
            *ahead = Some(Ahead::Refused(made));
            Err(true)
        }
        _ => Err(false),
    }
}

fn refused_ahead(wanted: Made) -> bool {
    matches!(&*held(&AHEAD), Some(Ahead::Refused(made)) if *made == wanted)
}

const AHEAD_WAIT: Duration = Duration::from_secs(20);

fn make_ahead(made: Made) {
    {
        let mut ahead = held(&AHEAD);
        match &*ahead {
            Some(Ahead::Making(m) | Ahead::Refused(m)) if *m == made => return,
            Some(Ahead::Made(f)) if f.made_for == made => return,
            Some(Ahead::Making(_) | Ahead::Cancelled) => return,
            _ => {}
        }
        if replacement::enabled() && made.generator == Generator::Dlss {
            drop(ahead.take());
            if !replacement::room(features_alive()) {
                return;
            }
        }
        *ahead = Some(Ahead::Making(made));
    }
    let spawned = std::thread::Builder::new().name("kelvaroq-fg-make".into()).spawn(move || {
        let began = Instant::now();
        let feature = made_on_own_list(made);
        let ms = began.elapsed().as_secs_f64() * 1e3;
        let mut ahead = held(&AHEAD);
        if matches!(&*ahead, Some(Ahead::Cancelled)) {
            *ahead = None;
            return;
        }
        match feature {
            Some(feature) => {
                tracing::info!(
                    generator = made.generator.name(),
                    made_ms = format_args!("{ms:.0}"),
                    "frame generation: feature made ahead, off the presenting thread"
                );
                *ahead = Some(Ahead::Made(Arc::new(feature)));
            }
            None => *ahead = Some(Ahead::Refused(made)),
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "frame generation: no thread to make the feature ahead");
        *held(&AHEAD) = Some(Ahead::Refused(made));
    }
}

fn made_on_own_list(made: Made) -> Option<Feature> {
    let host = crate::host::host()?;
    unsafe {
        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).ok()?;
        let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).ok()?;
        let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
        let feature = make_feature(&list, made);
        if list.Close().is_err() || host.run_own(&list, &fence, 1).is_err() {
            tracing::warn!("frame generation: the list that makes the feature ahead did not run");
            return None;
        }
        let began = Instant::now();
        while fence.GetCompletedValue() < 1 {
            if began.elapsed() > AHEAD_WAIT {
                tracing::warn!("frame generation: the feature's making did not finish on the card in {AHEAD_WAIT:?}");
                std::mem::forget((allocator, list, fence, feature));
                return None;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        feature
    }
}

enum Of {
    Ngx(NgxFeature),
    Fsr(crate::presentation::framegen::fsrfg::Context),
}

struct NgxFeature {
    handle: usize,
    params: usize,
}

static NGX_FEATURES_ALIVE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn features_alive() -> u64 {
    NGX_FEATURES_ALIVE.load(Relaxed)
}

pub(crate) fn lists_in_flight() -> Option<(u64, usize)> {
    let presenting = PRESENTING.try_lock().ok()?;
    let p = presenting.as_ref()?;
    let finished = unsafe { p.fence.GetCompletedValue() };
    Some((p.sent.saturating_sub(finished), p.retiring.len()))
}

impl Drop for NgxFeature {
    fn drop(&mut self) {
        let Some(ngx) = crate::presentation::upscale::dlss::ngx() else { return };
        let _held = crate::presentation::upscale::dlss::lock();
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if succeeded(result) || !replacement::enabled() {
                NGX_FEATURES_ALIVE.fetch_sub(1, Relaxed);
            }
            if !succeeded(result) {
                tracing::warn!(result = format_args!("{result:#x}"), "DLSS frame generation: the feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Generated(usize),
    Kept,
}

#[derive(Default)]
struct Retiring(Vec<(u64, Box<dyn std::any::Any + Send>)>);

impl Retiring {
    fn keep(&mut self, value: u64, thing: Box<dyn std::any::Any + Send>) {
        self.0.push((value, thing));
    }

    fn passed(&mut self, finished: u64) {
        self.0.retain(|(value, _)| *value > finished);
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

type OursNamed = (
    Arc<Pictures>,
    Arc<InputCopies>,
    Option<Arc<Feature>>,
    Option<Arc<crate::presentation::framegen::hudless::Picture>>,
);

struct GenerationNames {
    _ours: OursNamed,
    _title: Vec<Arc<crate::textures::resource::HostTexture>>,
}

impl GenerationNames {
    fn new(
        ours: OursNamed,
        shown: &Arc<crate::textures::resource::HostTexture>,
        over: &[Over],
    ) -> GenerationNames {
        GenerationNames {
            _ours: ours,
            _title: std::iter::once(shown)
                .chain(over.iter().map(|plane| plane.0))
                .cloned()
                .collect(),
        }
    }
}

struct Presenting {
    swap_chain: SwapChain,
    window: (Layout, DXGI_FORMAT),
    fence: ID3D12Fence,
    sent: u64,
    lists: Vec<OwnList>,
    pictures: Option<Arc<Pictures>>,
    feature: Option<Arc<Feature>>,
    sizes: replacement::Sizes,
    refused: Option<Made>,
    retiring: Retiring,
    waiting: VecDeque<(Instant, Shown)>,
    last: Option<Instant>,
    interval: Duration,
    earlier: Option<View>,
    anew: bool,
    step: Duration,
    failures: u32,
    again: bool,
    refresh: Option<u32>,
    dynamic_now: u32,
    dynamic_next: u32,
    dynamic_held: u32,
    card: Option<card_pace::Card<'static>>,
}

unsafe impl Send for Presenting {}
unsafe impl Send for NgxFeature {}
unsafe impl Sync for NgxFeature {}

static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

static WAITING: Condvar = Condvar::new();

impl Presenting {
    fn new(
        host: &Host,
        swap_chain: &SwapChain,
        window: (Layout, DXGI_FORMAT),
    ) -> Option<Presenting> {
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
        Some(Presenting {
            swap_chain: swap_chain.clone(),
            window,
            fence,
            sent: 0,
            lists: Vec::new(),
            pictures: None,
            feature: None,
            sizes: replacement::Sizes::default(),
            refused: None,
            retiring: Retiring::default(),
            waiting: VecDeque::new(),
            last: None,
            interval: Duration::from_micros(33_333),
            earlier: None,
            anew: true,
            step: Duration::from_micros(33_333),
            failures: 0,
            again: false,
            refresh: refresh_of(swap_chain),
            dynamic_now: 0,
            dynamic_next: 0,
            dynamic_held: 0,
            card: crate::host::swap_chain_queue().map(card_pace::Card::new),
        })
    }

    fn dynamic(&mut self, ceiling: u32) -> u32 {
        let hz = self.refresh.unwrap_or(DEFAULT_REFRESH);
        let limit = crate::submission::frame::displayed_cap();
        let hz = f64::from(limit.map_or(hz, |cap| cap.refresh(hz)));
        let title = 1.0 / self.interval.as_secs_f64().max(1e-3);
        let fits = ((hz * 1.05 / title).floor() as u32).saturating_sub(1).clamp(1, ceiling.max(1));
        if self.dynamic_now == 0 {
            self.dynamic_now = fits;
        } else if fits == self.dynamic_now {
            self.dynamic_held = 0;
        } else if fits == self.dynamic_next {
            self.dynamic_held += 1;
            if self.dynamic_held >= DYNAMIC_HOLD {
                tracing::debug!(
                    from = self.dynamic_now + 1,
                    to = fits + 1,
                    title_fps = format_args!("{title:.1}"),
                    refresh = hz,
                    "frame generation: dynamic multiplier changed"
                );
                self.dynamic_now = fits;
                self.dynamic_held = 0;
            }
        } else {
            self.dynamic_next = fits;
            self.dynamic_held = 1;
        }
        self.dynamic_now.clamp(1, ceiling.max(1))
    }

    fn run(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> Option<Turn> {
        let finished = self.let_go_run();
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "frame generation: no host list");
                        return None;
                    }
                }
            }
        };
        let own = &mut self.lists[index];
        let ran = unsafe {
            (|| -> windows::core::Result<Turn> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                let list2 = own.list.cast::<windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList2>().ok();
                let marker = list2.as_ref().map_or(0, |l| crate::diag::gpu_markers::enter(l, "frame generation's list", 0));
                record(&own.list);
                if let Some(l) = &list2 {
                    crate::diag::gpu_markers::exit(l, marker);
                }
                own.list.Close()?;
                host.run_for_present(&own.list, &self.fence, self.sent + 1)
            })()
        };
        match ran {
            Ok(turn) => {
                self.sent += 1;
                own.sent = self.sent;
                Some(turn)
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run");
                None
            }
        }
    }

    fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        match self.card.as_mut() {
            Some(card) => card.retire(self.sent, thing),
            None => self.retiring.keep(self.sent, thing),
        }
    }

    fn let_go_run(&mut self) -> u64 {
        let finished = unsafe { self.fence.GetCompletedValue() };
        self.retiring.passed(finished);
        if let Some(card) = self.card.as_mut() {
            card.passed(finished);
        }
        finished
    }

    fn show(&mut self, host: &Host, shown: Shown) {
        self.show_as(host, shown, false);
    }

    fn show_as(&mut self, host: &Host, shown: Shown, again: bool) -> bool {
        let Some(pictures) = self.pictures.clone() else { return false };
        self.show_from(host, &pictures, self.sent, shown, again, None)
    }

    fn show_from(
        &mut self,
        host: &Host,
        pictures: &Arc<Pictures>,
        written: u64,
        shown: Shown,
        again: bool,
        probe: Option<frame_hold::Probe<'_>>,
    ) -> bool {
        let source = match shown {
            Shown::Kept => &pictures.kept,
            Shown::Generated(i) => &pictures.generated[i],
        };
        let back = unsafe {
            let index = self.swap_chain.raw.GetCurrentBackBufferIndex();
            self.swap_chain.raw.GetBuffer::<ID3D12Resource>(index)
        };
        let Ok(back) = back else { return false };
        let (layout, format) = self.window;
        let size = layout.buffers;
        let (scene_space, interface_space) = crate::presentation::hdr::frame();
        let picture_format = DXGI_FORMAT(pictures.made_for.2);
        let lit = crate::presentation::hdr::on()
            && format == crate::presentation::hdr::FORMAT
            && !(scene_space == crate::presentation::hdr::space::G2084_P2020
                && picture_format == crate::presentation::hdr::FORMAT
                && pictures.over.is_empty()
                && crate::presentation::hdr::output_pq());
        let whole = !lit && layout.copies([pictures.made_for.0, pictures.made_for.1]);
        let mut panel = None;
        let mut snapped = None;
        let mut shot = None;
        let title = !again && matches!(shown, Shown::Kept);
        let record = |list: &ID3D12GraphicsCommandList| {
            let mut state = D3D12_RESOURCE_STATE_PRESENT;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                if *state != next {
                    unsafe { list.ResourceBarrier(&[transition(&back, *state, next)]) };
                    *state = next;
                }
            };
            unsafe {
                if whole {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    list.CopyResource(&back, source);
                }
                if !whole || !pictures.over.is_empty() {
                    to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                    if lit {
                        use crate::presentation::planes::Lit;
                        crate::presentation::planes::bars(host, list, &back, &layout);
                        let scene = Lit { texture: source, viewed: picture_format, space: scene_space };
                        let interface = pictures.over.first().map(|(plane, viewed)| Lit {
                            texture: plane,
                            viewed: *viewed,
                            space: interface_space.unwrap_or(crate::presentation::hdr::space::G22_P709),
                        });
                        crate::presentation::planes::record_hdr(host, list, &back, &layout, format, &scene, interface.as_ref());
                    } else {
                        if !whole {
                            crate::presentation::planes::bars(host, list, &back, &layout);
                            crate::presentation::planes::record(host, list, &back, &layout, format, source, picture_format, false);
                        }
                        for (plane, viewed) in &pictures.over {
                            crate::presentation::planes::record(host, list, &back, &layout, format, plane, *viewed, true);
                        }
                    }
                }
                if title && crate::overlay::bench::shots::due(size, format) {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                    shot = crate::overlay::bench::shots::record(&host.device, list, &back, layout.picture);
                }
                if crate::overlay::shown() {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                    panel = crate::overlay::record(host, list, &back, format, size[0], size[1]);
                }
                if crate::diag::shown_snaps::due() {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                    snapped = crate::diag::shown_snaps::record(&host.device, list, &back);
                }
                to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
            }
        };
        let turn = if self.card.is_some() {
            self.run_on_own_queue(host, written, record)
        } else {
            self.run(host, record)
        };
        let ran = turn.is_some();
        if ran {
            crate::host::wrote_buffer(self.card.is_some());
            if let Some(card) = self.card.as_mut() {
                card.shown_at = card.sent;
            }
        }
        let finish = |this: &mut Self| {
            if let Some(panel) = panel {
                this.retire(drain::boxed(Work::Panel, panel));
            }
            if let Some(shot) = shot {
                if ran {
                    crate::overlay::bench::shots::sent(host, shot);
                } else {
                    crate::overlay::bench::shots::not_sent(shot);
                }
            }
            if let Some(snap) = snapped {
                if ran {
                    let by = match shown {
                        _ if again => crate::presentation::keep_alive::By::KeepAlive,
                        Shown::Generated(_) => crate::presentation::keep_alive::By::Generated,
                        Shown::Kept => crate::presentation::keep_alive::By::Title,
                    };
                    crate::diag::shown_snaps::sent(host, snap, by);
                } else {
                    crate::diag::shown_snaps::not_sent(snap);
                }
            }
        };
        let generated = matches!(shown, Shown::Generated(_));
        if let Some(turn) = turn.filter(Turn::held) {
            let shown = self.present(generated, again, probe, Some(turn));
            finish(self);
            shown
        } else {
            finish(self);
            ran && self.present(generated, again, probe, None)
        }
    }

    fn present(&self, generated: bool, again: bool, probe: Option<frame_hold::Probe<'_>>, turn: Option<Turn>) -> bool {
        if again {
            let result = crate::host::queue_lock::serial_apart(self.card.is_some(), || unsafe {
                crate::presentation::antilag::frame_type(false);
                self.swap_chain.present()
            });
            drop(turn);
            crate::diag::dark_entry::presented(By::KeepAlive, result.0 == 0);
            return result.is_ok();
        }
        let _zone = kelvaroq_tracy::zone!("frame generation: swap chain Present");
        crate::diag::frame_file::presenting(self.swap_chain.raw.as_raw() as usize, generated);
        if !generated {
            crate::diag::teleport::observe_camera();
        }
        let called = crate::diag::present_times::stamp();
        let present_start = crate::diag::load_stall::stamp();
        let result = crate::host::queue_lock::serial_apart(self.card.is_some(), || {
            let present = || {
                crate::presentation::antilag::frame_type(generated);
                unsafe { self.swap_chain.present() }
            };
            match (probe, &self.card) {
                (Some(probe), Some(card)) => probe.present(&self.fence, card, present),
                _ => present(),
            }
        });
        drop(turn);
        let shown = crate::host::presented(result);
        crate::diag::load_stall::presented(present_start, generated);
        let picture = if generated { crate::diag::present_times::Picture::Generated } else { crate::diag::present_times::Picture::Title };
        crate::diag::present_times::presented(&self.swap_chain.raw, picture, called);
        crate::host::shown_how(&self.swap_chain.raw);
        let by = if generated { By::Generated } else { By::Title };
        crate::diag::dark_entry::presented(by, shown);
        crate::presentation::keep_alive::shown(by);
        PRESENTED.fetch_add(1, Relaxed);
        true
    }

    fn catch_up(&mut self, host: &Host) {
        if self.card.is_some() {
            self.catch_up_card(host, u64::MAX);
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        for (_, shown) in waiting {
            match shown {
                Shown::Generated(_) => {
                    DROPPED.fetch_add(1, Relaxed);
                }
                Shown::Kept => {
                    LATE.fetch_add(1, Relaxed);
                    self.show(host, Shown::Kept);
                }
            }
        }
    }

    fn wait(&self) {
        let until = Instant::now() + Duration::from_secs(2);
        while unsafe { self.fence.GetCompletedValue() } < self.sent && Instant::now() < until {
            std::thread::sleep(Duration::from_micros(200));
        }
        if let Some(card) = &self.card {
            while card.queue.completed() < card.sent && Instant::now() < until {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }

    fn pictures_for(
        &mut self,
        size: [u32; 2],
        format: DXGI_FORMAT,
        count: usize,
        over: &[Over],
        trace: &mut super::trace::Frame,
    ) -> Option<Arc<Pictures>> {
        let made = planes::prepare(
            self.pictures.as_ref(),
            (size[0], size[1], format.0),
            count,
            over,
            planes::reuse(),
            |desc, state| {
                trace.note(|d| {
                    if state == PICTURE_REST {
                        d.scene_allocations += 1;
                    } else {
                        d.overlay_allocations += 1;
                    }
                });
                texture(desc, state)
            },
        )?;
        if self.pictures.as_ref().is_some_and(|p| Arc::ptr_eq(p, &made)) {
            return Some(made);
        }
        if let Some(old) = self.pictures.replace(made.clone()) {
            self.retire(drain::boxed(Work::Replacement, old));
        }
        Some(made)
    }
}

fn refresh_of(swap_chain: &SwapChain) -> Option<u32> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITORINFO, MONITORINFOEXW};
    let desc = unsafe {
        swap_chain
            .raw
            .GetContainingOutput()
            .and_then(|output| output.GetDesc())
    }
    .ok()?;
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(desc.Monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool() {
        return None;
    }
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let got = unsafe { EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) };
    (got.as_bool() && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

fn make_feature(list: &ID3D12GraphicsCommandList, made: Made) -> Option<Feature> {
    let _zone = kelvaroq_tracy::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let of = match made.generator {
        Generator::Xess => None,
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        Generator::Fsr => match crate::presentation::framegen::fsrfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render, made.flags, None) {
            Ok(context) => Some(Of::Fsr(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    "FSR frame generation: {why}; the title's frames are presented as they are"
                );
                None
            }
        },
    };
    memory("right after the frame generation feature is made");
    let of = of?;
    FEATURES[made.generator.index()].fetch_add(1, Relaxed);
    match &of {
        Of::Ngx(_) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            generated_each = generated_each(),
            "DLSS frame generation: feature made"
        ),
        Of::Fsr(context) => {
            *held(&FSR_RUNS) = Some(context.provider.clone());
            tracing::info!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                version = %context.provider.label(),
                from_driver = context.provider.from_driver(),
                card_memory_mb = context.memory / (1 << 20),
                "FSR frame generation: context made"
            );
        }
    }
    Some(Feature { of, made_for: made })
}

fn make_ngx(list: &ID3D12GraphicsCommandList, picture: (u32, u32, i32), render: [u32; 2]) -> Option<NgxFeature> {
    let ngx = crate::presentation::upscale::dlss::ngx()?;
    let _held = crate::presentation::upscale::dlss::lock();
    let mut params = std::ptr::null_mut();
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        tracing::error!(result = format_args!("{result:#x}"), "DLSS frame generation: no parameter map");
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);
    crate::presentation::upscale::ngx_memory::give(&map);
    let mut handle = std::ptr::null_mut();
    let result = unsafe { (ngx.create)(list.as_raw(), NGX_FEATURE_FRAME_GENERATION, params, &mut handle) };
    if !succeeded(result) || handle.is_null() {
        unsafe { (ngx.destroy)(params) };
        tracing::error!(
            result = format_args!("{result:#x}"),
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            "DLSS frame generation: the feature could not be made; the title's frames are presented as they are"
        );
        if let Some(why) = given_up_after(result) {
            give_up(
                Generator::Dlss,
                GiveUp::NgxRefused(result),
                format_args!("{why}"),
            );
        }
        return None;
    }
    NGX_FEATURES_ALIVE.fetch_add(1, Relaxed);
    Some(NgxFeature { handle: handle as usize, params: params as usize })
}

pub(crate) fn colour_buffers_hdr(format: DXGI_FORMAT, transfer: crate::presentation::hdr::Transfer) -> bool {
    format == DXGI_FORMAT_R16G16B16A16_FLOAT
        || (format == crate::presentation::hdr::FORMAT && matches!(transfer, crate::presentation::hdr::Transfer::Pq { .. }))
}

struct Evaluation<'a> {
    feature: &'a NgxFeature,
    pictures: &'a Pictures,
    inputs: &'a Inputs,
    view: &'a View,
    clip_to_earlier: [[f32; 4]; 4],
    earlier_to_clip: [[f32; 4]; 4],
    reset: bool,
    count: u32,
    hudless: Option<&'a ID3D12Resource>,
}

fn evaluate(list: &ID3D12GraphicsCommandList, e: &Evaluation, index: u32) -> u32 {
    let Some(ngx) = crate::presentation::upscale::dlss::ngx() else { return 0xBAD0_0000 };
    let map = Map { params: e.feature.params as *mut Params, layout: ngx.layout };
    let (inputs, view) = (e.inputs, e.view);
    let to_clip = single(&view.to_clip);
    let from_clip = single(&view.from_clip);
    let identity = camera::IDENTITY;
    let [right, up, forward, at] = view.axes();
    let (width, height) = (inputs.render[0].max(1) as f32, inputs.render[1].max(1) as f32);
    let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
    let _held = crate::presentation::upscale::dlss::lock();
    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(c"DLSSG.HUDLess", e.hudless.map_or(std::ptr::null_mut(), |t| t.as_raw()));
    map.set_resource(c"DLSSG.UI", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UIAlpha", std::ptr::null_mut());
    map.set_resource(c"DLSSG.BidirectionalDistortionField", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputInterpolated", e.pictures.generated[index as usize - 1].as_raw());
    map.set_resource(c"DLSSG.OutputReal", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputDisableInterpolation", std::ptr::null_mut());
    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_pointer(c"DLSSG.CameraViewToClip", to_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToCameraView", from_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToLensClip", identity.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToPrevClip", e.clip_to_earlier.as_ptr().cast());
    map.set_pointer(c"DLSSG.PrevClipToClip", e.earlier_to_clip.as_ptr().cast());
    map.set_f32(c"DLSSG.JitterOffsetX", 2.0 * inputs.jitter[0] / width);
    map.set_f32(c"DLSSG.JitterOffsetY", -2.0 * inputs.jitter[1] / height);
    map.set_f32(c"DLSSG.MvecScaleX", scale(inputs.vectors_scale[0]));
    map.set_f32(c"DLSSG.MvecScaleY", scale(inputs.vectors_scale[1]));
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    for (names, v) in [
        ([c"DLSSG.CameraPosX", c"DLSSG.CameraPosY", c"DLSSG.CameraPosZ"], at),
        ([c"DLSSG.CameraUpX", c"DLSSG.CameraUpY", c"DLSSG.CameraUpZ"], up),
        ([c"DLSSG.CameraRightX", c"DLSSG.CameraRightY", c"DLSSG.CameraRightZ"], right),
        ([c"DLSSG.CameraFwdX", c"DLSSG.CameraFwdY", c"DLSSG.CameraFwdZ"], forward),
    ] {
        for (name, value) in names.into_iter().zip(v) {
            map.set_f32(name, value);
        }
    }
    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", view.fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", view.aspect);
    let format = DXGI_FORMAT(e.pictures.made_for.2);
    map.set_u32(c"DLSSG.ColorBuffersHDR", u32::from(colour_buffers_hdr(format, crate::presentation::hdr::transfer(format))));
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);
    for (base, size, used) in [
        ([c"DLSSG.MVecsSubrectBaseX", c"DLSSG.MVecsSubrectBaseY"], [c"DLSSG.MVecsSubrectWidth", c"DLSSG.MVecsSubrectHeight"], inputs.vectors_size),
        ([c"DLSSG.DepthSubrectBaseX", c"DLSSG.DepthSubrectBaseY"], [c"DLSSG.DepthSubrectWidth", c"DLSSG.DepthSubrectHeight"], inputs.render),
    ] {
        map.set_u32(base[0], 0);
        map.set_u32(base[1], 0);
        map.set_u32(size[0], used[0]);
        map.set_u32(size[1], used[1]);
    }
    unsafe { (ngx.evaluate)(list.as_raw(), e.feature.handle as *const c_void, map.params, std::ptr::null()) }
}

pub(crate) type Over<'a> = (&'a Arc<crate::textures::resource::HostTexture>, DXGI_FORMAT);

fn given_up_after(result: u32) -> Option<String> {
    let name = match result {
        0xBAD0_0001 => "FeatureNotSupported",
        0xBAD0_0004 => "FeatureNotFound",
        _ => return None,
    };
    Some(format!("NGX refuses to make its feature ({name}, {result:#x}) whatever the picture's size"))
}

fn give_up(generator: Generator, cause: GiveUp, why: std::fmt::Arguments) {
    let at_s = crate::diag::start_memory::since_start_s() as u64;
    if keep_first(
        &GAVE_UP[generator.index()],
        refused(cause.why(at_s), why.to_string()),
    ) {
        let after = if ASKED_GENERATOR.load(Relaxed) == 0 {
            "the other generator takes over where it can"
        } else {
            "the title's frames are presented as they are"
        };
        tracing::error!("{} frame generation is off for the rest of the run: {why}; {after}", generator.name());
    }
}

fn keep_first(slot: &OnceLock<Refused>, cause: Refused) -> bool {
    slot.set(cause).is_ok()
}

fn forget_inputs() {
    held(&PENDING).clear();
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    *held(&COPIES) = None;
    crate::presentation::framegen::hudless::forget();
}

fn switch(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &SwapChain,
    window: (Layout, DXGI_FORMAT),
    (generator, wanted, dynamic): (Generator, u32, bool),
) -> u32 {
    let current = CEILING.load(Relaxed);
    if wanted == current && (wanted == 0 || (running() == Some(generator) && DYNAMIC_RUNNING.load(Relaxed) == dynamic)) {
        return current;
    }
    if wanted == 0 {
        if let Some(mut p) = presenting.take() {
            p.catch_up(host);
            p.wait();
            frame_hold::drained(&p, frame_hold::Drain::GenerationOff);
        }
        if replacement::enabled() {
            replacement::cancel(&mut held(&AHEAD));
        }
        forget_inputs();
        GENERATED_EACH.store(0, Relaxed);
        CEILING.store(0, Relaxed);
        DYNAMIC_RUNNING.store(false, Relaxed);
        RUNNING.store(0, Relaxed);
        tracing::info!("frame generation: off; the title's frames are presented as they are");
        return 0;
    }
    match presenting {
        Some(p) => {
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
            p.dynamic_now = 0;
            p.refresh = refresh_of(swap_chain);
        }
        None => {
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else {
                give_up(generator, GiveUp::NoFence, format_args!("no fence"));
                return 0;
            };
            *presenting = Some(made);
            static PACER: Once = Once::new();
            PACER.call_once(|| {
                let _ = std::thread::Builder::new().name("kelvaroq-frame-pacer".into()).spawn(pacer);
            });
        }
    }
    GENERATED_EACH.store(wanted, Relaxed);
    CEILING.store(wanted, Relaxed);
    DYNAMIC_RUNNING.store(dynamic, Relaxed);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    if dynamic {
        let refresh = presenting.as_ref().and_then(|p| p.refresh);
        tracing::info!(
            most = wanted,
            refresh = ?refresh,
            "{} frame generation: on, dynamic: 1 to {wanted} generated to each frame of the title (2x to {}x), as \
             many as the display's refresh rate takes ({} Hz{})",
            generator.name(),
            wanted + 1,
            refresh.unwrap_or(DEFAULT_REFRESH),
            if refresh.is_none() { ", taken: the system did not say" } else { "" }
        );
    } else {
        tracing::info!(
            generated_each = wanted,
            "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
            generator.name(),
            wanted + 1
        );
    }
    wanted
}

pub(crate) fn present(
    host: &Host,
    swap_chain: &SwapChain,
    shown: &Arc<crate::textures::resource::HostTexture>,
    over: &[Over],
    size: [u32; 2],
    window: Layout,
    (scene_format, format): (DXGI_FORMAT, DXGI_FORMAT),
    trace: &mut super::trace::Frame,
) -> bool {
    let target = wanted();
    trace.note(|d| d.route = target.0.name());
    if target.1 == 0 && CEILING.load(Relaxed) == 0 {
        return false;
    }
    let mut presenting = held(&PRESENTING);
    let _zone = kelvaroq_tracy::zone!("frame generation: present");
    let ceiling = switch(&mut presenting, host, swap_chain, (window, format), target);
    if ceiling == 0 {
        return false;
    }
    crate::presentation::framegen::fsrswap::present_plain();
    let generator = target.0;
    let Some(p) = presenting.as_mut() else { return false };
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
    }
    match p.card.as_ref().map(|card| card.frame) {
        Some(frame) => p.catch_up_card(host, frame),
        None => p.catch_up(host),
    }
    p.let_go_run();
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    if let Some(last) = p.last.replace(now) {
        p.step = now.duration_since(last);
        let step = p.step.clamp(Duration::from_millis(4), Duration::from_millis(100));
        p.interval = (p.interval + step) / 2;
    }
    let inputs = held(&SUBMITTED).take();
    let hudless = crate::presentation::framegen::hudless::take(&shown.texture, over.is_empty(), size, format, generator.name());
    trace.note(|d| d.hudless = hudless.is_some());
    trace.note(|d| d.render = inputs.as_ref().map(|i| i.render));
    let aside = |p: &mut Presenting, counter: &AtomicU64| {
        PASSED_THROUGH.store(true, Relaxed);
        counter.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
        p.again = false;
        if p.card.is_some() {
            p.catch_up(host);
        }
        false
    };
    if trace.read_now {
        trace.note(|d| d.decision = "readback");
        return aside(p, &STEPPED_ASIDE);
    }
    let recover = crate::presentation::upscale::recovery::enabled();
    if !planes::can_copy(scene_format, format, recover) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                scene = scene_format.0,
                output = format.0,
                "frame generation: using native composition for a different scene format"
            );
        }
        trace.note(|d| d.decision = "scene_format");
        return aside(p, &STEPPED_ASIDE);
    }
    let Some(inputs) = inputs else {
        if generator == Generator::Dlss
            && p.feature.is_none()
            && let Some(render) = crate::presentation::upscale::dlss::context_render()
        {
            let made = Made { generator, picture: (size[0], size[1], format.0), render, flags: 0 };
            if p.refused != Some(made) && p.ready_for(made, now) {
                make_ahead(made);
            }
        }
        trace.note(|d| d.decision = "no_dispatch");
        return aside(p, &NO_INPUTS);
    };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: the title's viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        trace.note(|d| d.decision = "camera");
        return aside(p, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window.buffers[0], window.buffers[1]),
                placed = ?window.picture,
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    let picture = (size[0], size[1], format.0);
    let wanted = Made {
        generator,
        picture,
        render: inputs.render,
        flags: match generator {
            Generator::Dlss | Generator::Xess => 0,
            Generator::Fsr => {
                crate::presentation::framegen::fsrfg::flags(inputs.depth_inverted, inputs.vectors_jittered, inputs.vectors_at_output, format)
            }
        },
    };
    if !p.ready_for(wanted, now) {
        trace.note(|d| d.decision = "changing_size");
        return aside(p, &MAKING_AHEAD);
    }
    if p.refused == Some(wanted) {
        trace.note(|d| d.decision = "feature_refused");
        return aside(p, failed);
    }
    if p.feature.as_ref().is_none_or(|f| f.made_for != wanted) {
        match take_ahead(wanted) {
            Ok(new) => {
                if let Some(old) = p.feature.replace(new) {
                    p.retire(drain::boxed(Work::Replacement, old));
                }
            }
            Err(under_way) => {
                if refused_ahead(wanted) {
                    p.refused = Some(wanted);
                    trace.note(|d| d.decision = "feature_refused");
                    return aside(p, failed);
                }
                if !under_way {
                    make_ahead(wanted);
                }
                trace.note(|d| d.decision = "making_feature");
                return aside(p, &MAKING_AHEAD);
            }
        }
    }
    if let Some(card) = p.card.as_mut() {
        std::mem::swap(&mut p.pictures, &mut card.spare);
        card.frame += 1;
    }
    let each = if target.2 { p.dynamic(ceiling) } else { ceiling };
    let Some(pictures) = p.pictures_for(size, format, ceiling as usize, over, trace) else {
        trace.note(|d| d.decision = "no_textures");
        give_up(
            generator,
            GiveUp::NoTextures,
            format_args!("no textures for the generated frames"),
        );
        return aside(p, failed);
    };
    let Some(motion) = view.motion(p.earlier, p.anew || inputs.reset) else {
        trace.note(|d| d.decision = "camera");
        return aside(p, &NO_CAMERA);
    };
    let reset = motion.reset;
    trace.note(|d| d.reset = Some(reset));
    let feature = p.feature.clone().filter(|f| f.made_for == wanted);
    let mut failure: Option<String> = None;
    let swap_chain = p.swap_chain.raw.as_raw();
    let frame_ms = p.step.as_secs_f32() * 1000.0;
    let mut pair = None;
    if let Some(Err(e)) = p.card.as_ref().map(|card| card.queue.graphics_after(&card.queue.fence, card.shown_at)) {
        trace.note(|d| d.decision = "queue_wait_failed");
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(error = %e, "frame generation: the generation could not wait for the swap chain's own queue; such frames are presented as they are (said once; counted)");
        }
        return aside(p, failed);
    }
    let ran = p.run(host, |list| {
        unsafe {
            let (mut read, mut unread) = crate::submission::barriers::bracket(shown, crate::submission::barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                crate::submission::barriers::bracket_into(
                    plane.0,
                    crate::submission::barriers::ACCESS_COPY_SOURCE,
                    &mut read,
                    &mut unread,
                );
            }
            crate::submission::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                PICTURE_REST,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(
                    ours,
                    OVER_REST,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                )]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(
                    ours,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    OVER_REST,
                )]);
            }
            crate::submission::barriers::record_textures(list, &unread);
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
            )]);
            if let Some(feature) = &feature {
                let to_write: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, PICTURE_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS))
                    .collect();
                list.ResourceBarrier(&to_write);
                match &feature.of {
                    Of::Ngx(ngx) => {
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier: motion.to_previous,
                            earlier_to_clip: motion.to_current,
                            reset,
                            count: each,
                            hudless: hudless.as_ref().map(|h| &h.texture),
                        };
                        for index in 1..=each {
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                failure = Some(format!("an evaluation returned {result:#x}"));
                                break;
                            }
                        }
                    }
                    Of::Fsr(context) => {
                        let [right, up, forward, position] = view.axes();
                        let frame = crate::presentation::framegen::fsrfg::Frame {
                            swap_chain,
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            output: &pictures.generated[0],
                            size,
                            format,
                            render: inputs.render,
                            jitter: inputs.jitter,
                            vectors_scale: inputs.vectors_scale,
                            planes: inputs.planes,
                            fov: inputs.fov,
                            frame_ms,
                            reset,
                            position,
                            up,
                            right,
                            forward,
                            hudless: hudless.as_ref().map(|h| &h.texture),
                        };
                        failure = context.generate(list, &frame).err();
                    }
                }
                let to_show: Vec<_> = pictures
                    .generated
                    .iter()
                    .map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST))
                    .collect();
                list.ResourceBarrier(&to_show);
            }
            list.ResourceBarrier(&[transition(
                &pictures.kept,
                D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                PICTURE_REST,
            )]);
            if let Some(h) = &hudless
                && crate::diag::hudless_snaps::due()
            {
                pair = crate::diag::hudless_snaps::record(
                    &host.device,
                    list,
                    &pictures.kept,
                    &h.texture,
                );
            }
        }
    }).is_some();
    if let Some(pair) = pair {
        if ran {
            crate::diag::hudless_snaps::sent(host, pair, generator.name());
        } else {
            crate::diag::hudless_snaps::not_sent(pair);
        }
    }
    let names = GenerationNames::new(
        (
            pictures.clone(),
            inputs.copies.clone(),
            feature.clone(),
            hudless.clone(),
        ),
        shown,
        over,
    );
    let hold = frame_hold::retire(
        names,
        ran && feature.is_some()
            && failure.is_none()
            && frame_hold::wanted(generator, each, p.card.is_some()),
        |objects| p.retire(objects),
    );
    if !ran {
        trace.note(|d| d.decision = "list_failed");
        give_up(
            generator,
            GiveUp::ListNotRun,
            format_args!("a list of ours did not run"),
        );
        return aside(p, failed);
    }
    let route = planes::after_evaluation(feature.is_some(), failure.is_none(), recover);
    if route != planes::Route::Generated {
        PASSED_THROUGH.store(true, Relaxed);
        trace.note(|d| d.decision = "evaluation_failed");
        if let Some(why) = failure {
            static SAID: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if p.failures >= FAILURES_TO_GIVE_UP {
                give_up(
                    generator,
                    GiveUp::Failures,
                    format_args!(
                        "{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}"
                    ),
                );
            }
        }
        if route == planes::Route::Native {
            if feature.is_none() {
                static SAID: AtomicBool = AtomicBool::new(false);
                if !SAID.swap(true, Relaxed) {
                    tracing::warn!("frame generation: no matching feature, using native composition");
                }
            }
            return aside(p, failed);
        }
        failed.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
        if p.card.is_some() {
            p.catch_up(host);
        }
        p.show(host, Shown::Kept);
        p.again = true;
        return true;
    }
    trace.note(|d| d.decision = "generated");
    p.failures = 0;
    p.anew = false;
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    GENERATED_EACH.store(each, Relaxed);
    PASSED_THROUGH.store(false, Relaxed);
    let step = p.interval / (each + 1);
    let step = crate::submission::frame::displayed_cap().map_or(step, |cap| cap.step(step));
    crate::presentation::antilag::frame_rendered();
    if let Some(card) = p.card.as_mut() {
        card.queue_frame(&pictures, p.sent, each, step, now, hold);
        p.again = true;
        drop(presenting);
        WAITING.notify_one();
        return true;
    }
    let start = if made_on() { made_start(&p.fence, p.sent, now, step) } else { now };
    p.show(host, Shown::Generated(0));
    for (k, at) in series_from(start, step, each).into_iter().enumerate().skip(1) {
        let shown = if (k as u32) < each { Shown::Generated(k) } else { Shown::Kept };
        p.waiting.push_back((at, shown));
    }
    p.again = true;
    drop(presenting);
    WAITING.notify_one();
    true
}

pub(crate) fn before_resize() {
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return };
    DROPPED.fetch_add(p.waiting.len() as u64, Relaxed);
    p.waiting.clear();
    if let Some(card) = p.card.as_mut() {
        card.forget();
    }
    p.anew = true;
    p.earlier = None;
    p.again = false;
    p.wait();
    frame_hold::drained(p, frame_hold::Drain::Resize);
}

pub(crate) fn show_again(host: &Host) -> crate::presentation::keep_alive::Showing {
    use crate::presentation::keep_alive::Showing;
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return Showing::Nothing };
    if !p.again || p.pictures.is_none() {
        return Showing::Nothing;
    }
    if !p.waiting.is_empty() || p.card.as_ref().is_some_and(|card| !card.waiting.is_empty()) {
        return Showing::Busy;
    }
    if p.show_as(host, Shown::Kept, true) { Showing::Shown } else { Showing::Failed }
}

pub(crate) fn idle() -> bool {
    held(&PRESENTING).as_ref().is_none_or(|p| p.waiting.is_empty() && p.card.as_ref().is_none_or(|card| card.waiting.is_empty()))
}

fn pacer() {
    crate::host::frame_thread();
    let Some(host) = crate::host::host() else { return };
    if let Some(queue) = crate::host::swap_chain_queue() {
        card_pace::pacer(host, queue);
        return;
    }
    let mut presenting = held(&PRESENTING);
    loop {
        let due = presenting.as_ref().and_then(|p| p.waiting.front().map(|(at, _)| *at));
        presenting = match due {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(at) => {
                let now = Instant::now();
                if at > now {
                    WAITING.wait_timeout(presenting, at - now).unwrap_or_else(|e| e.into_inner()).0
                } else {
                    if let Some(p) = presenting.as_mut()
                        && let Some((at, shown)) = p.waiting.pop_front()
                    {
                        let half = p.interval / (GENERATED_EACH.load(Relaxed).max(1) + 1) / 2;
                        if made_on() && matches!(shown, Shown::Generated(_)) && now.saturating_duration_since(at) > half {
                            OVERDUE.fetch_add(1, Relaxed);
                            DROPPED.fetch_add(1, Relaxed);
                        } else {
                            let _zone = kelvaroq_tracy::zone!("frame generation: show a waiting picture");
                            p.show(host, shown);
                        }
                    }
                    presenting
                }
            }
        };
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let seconds = held(&LAST).replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f64());
    if generated_each() == 0 && TITLE_FRAMES.load(Relaxed) == 0 {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr] = [Generator::Dlss, Generator::Fsr].map(|g| g.index());
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    tracing::debug!(
        "  frame generation {}: per second {:.1} frames generated by DLSS and {:.1} by FSR, {:.1} presented by \
         it, {:.1} of the title's frames; per frame of the title {:.2} input copies, {:.2} presented as they are \
         for no submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} failed with DLSS and \
         {:.2} with FSR (generation, feature or list), {:.2} resets, {:.2} of its own pictures shown late (the \
         next frame was there), {:.2} generated pictures let go; {} inputs of lists never submitted; since the \
         start {} DLSS features and {} FSR contexts made, {} input copy pairs",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(take(&GENERATED[dlss])),
        per_second(take(&GENERATED[fsr])),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&RESETS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        UNSUBMITTED.swap(0, Relaxed),
        FEATURES[dlss].load(Relaxed),
        FEATURES[fsr].load(Relaxed),
        COPIES_MADE.load(Relaxed),
    );
}
