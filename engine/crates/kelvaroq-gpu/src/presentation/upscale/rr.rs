// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod camera;
mod guides;

pub(super) use camera::cut;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use crate::device::object::This;
use crate::presentation::framegen::dlssfg::Camera;

pub(crate) const FEATURE: i32 = 13;
pub(crate) const DENOISE_MODE_UNIFIED: i32 = 1;
pub(crate) const ROUGHNESS_PACKED: u32 = 1;
pub(crate) const DEPTH_HARDWARE: u32 = 1;
const PRESET_DEFAULT: u32 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Auto,
    On,
    Off,
}

impl Switch {
    pub fn word(self) -> &'static str {
        match self {
            Switch::Auto => "auto",
            Switch::On => "on",
            Switch::Off => "off",
        }
    }
}

pub(crate) fn parse_switch(value: Option<&str>) -> Option<Switch> {
    match value.map(str::trim) {
        None | Some("") => Some(Switch::Auto),
        Some("1") => Some(Switch::On),
        Some("0") => Some(Switch::Off),
        Some(v) if v.eq_ignore_ascii_case("auto") => Some(Switch::Auto),
        Some(_) => None,
    }
}

pub fn switch() -> Switch {
    static READ: OnceLock<Switch> = OnceLock::new();
    *READ.get_or_init(|| {
        let value = std::env::var("KELVAROQ_DLSS_RR").ok();
        let switch = parse_switch(value.as_deref()).unwrap_or_else(|| {
            tracing::warn!(
                value = value.as_deref().unwrap_or_default(),
                "DLSS Ray Reconstruction: KELVAROQ_DLSS_RR is neither 0, 1 nor auto: auto (the player's choice)"
            );
            Switch::Auto
        });
        if switch != Switch::Auto {
            tracing::info!(switch = switch.word(), "DLSS Ray Reconstruction: set by KELVAROQ_DLSS_RR over the player's choice");
        }
        switch
    })
}

pub fn forced() -> Option<bool> {
    match switch() {
        Switch::Auto => None,
        Switch::On => Some(true),
        Switch::Off => Some(false),
    }
}

static SETTING: AtomicBool = AtomicBool::new(false);

pub fn set_setting(on: bool) {
    let was = SETTING.swap(on, Relaxed);
    if was != on {
        tracing::info!(on, "DLSS Ray Reconstruction: the player's choice (graphics.json dlss_rr)");
        if on {
            FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).forgive();
        }
    }
    watch_update();
}

pub fn setting() -> bool {
    SETTING.load(Relaxed)
}

pub fn asked() -> bool {
    asked_by(switch(), setting())
}

fn asked_by(switch: Switch, setting: bool) -> bool {
    match switch {
        Switch::On => true,
        Switch::Off => false,
        Switch::Auto => setting,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    On,
    Waiting,
    OffByPlayer,
    OffByEnv,
    NoDlss,
    DriverOld,
    ModelMissing,
    NotAvailable,
    UpscalerNotDlss,
    RtOff,
    NotHdr,
    CardMemory,
    NoCamera,
    GuidesMissing,
    GuidesFailed,
    CreateFailed,
    EvaluateFailed,
}

impl Reason {
    pub const ALL: [Reason; 17] = [
        Reason::On,
        Reason::Waiting,
        Reason::OffByPlayer,
        Reason::OffByEnv,
        Reason::NoDlss,
        Reason::DriverOld,
        Reason::ModelMissing,
        Reason::NotAvailable,
        Reason::UpscalerNotDlss,
        Reason::RtOff,
        Reason::NotHdr,
        Reason::CardMemory,
        Reason::NoCamera,
        Reason::GuidesMissing,
        Reason::GuidesFailed,
        Reason::CreateFailed,
        Reason::EvaluateFailed,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Reason::On => "on",
            Reason::Waiting => "waiting",
            Reason::OffByPlayer => "off_by_player",
            Reason::OffByEnv => "off_by_env",
            Reason::NoDlss => "no_dlss",
            Reason::DriverOld => "driver_old",
            Reason::ModelMissing => "model_missing",
            Reason::NotAvailable => "not_available",
            Reason::UpscalerNotDlss => "upscaler_not_dlss",
            Reason::RtOff => "rt_off",
            Reason::NotHdr => "not_hdr",
            Reason::CardMemory => "card_memory",
            Reason::NoCamera => "no_camera",
            Reason::GuidesMissing => "guides_missing",
            Reason::GuidesFailed => "guides_failed",
            Reason::CreateFailed => "create_failed",
            Reason::EvaluateFailed => "evaluate_failed",
        }
    }

    pub fn english(self) -> &'static str {
        match self {
            Reason::On => "DLSS Ray Reconstruction evaluates the title's dispatches.",
            Reason::Waiting => "Asked for: it starts at the title's next upscaler dispatch.",
            Reason::OffByPlayer => "Off: the player's choice.",
            Reason::OffByEnv => "Off: KELVAROQ_DLSS_RR=0.",
            Reason::NoDlss => "DLSS is not there on this card.",
            Reason::DriverOld => "NVIDIA's driver is too old for it.",
            Reason::ModelMissing => "NVIDIA's model nvngx_dlssd.dll is not beside DLSS's.",
            Reason::NotAvailable => "NGX does not offer it on this card or driver.",
            Reason::UpscalerNotDlss => "Another upscaler than DLSS answers the title.",
            Reason::RtOff => "Host ray tracing is off.",
            Reason::NotHdr => "The title's upscaler context is not HDR.",
            Reason::CardMemory => "The card's memory is short: the title's G-buffer shares its pages with later passes.",
            Reason::NoCamera => "The title's camera is not read: Super Resolution runs meanwhile.",
            Reason::GuidesMissing => "The title's G-buffer is not found readable: Super Resolution runs meanwhile.",
            Reason::GuidesFailed => "The guides' pass could not be made: off for this run.",
            Reason::CreateFailed => "NGX refused to make the feature: off for this run.",
            Reason::EvaluateFailed => "NGX refused an evaluation: off for this run.",
        }
    }

    fn for_the_run(self) -> bool {
        matches!(self, Reason::GuidesFailed | Reason::CreateFailed | Reason::EvaluateFailed)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Probe {
    pub(crate) available: Option<i32>,
    pub(crate) needs_driver: Option<i32>,
    pub(crate) min_driver: [Option<i32>; 2],
    pub(crate) init_result: Option<i32>,
    pub(crate) model: bool,
}

pub(crate) fn support_of(probe: &Probe) -> Result<(), Reason> {
    if probe.needs_driver.is_some_and(|v| v != 0) {
        return Err(Reason::DriverOld);
    }
    if probe.available == Some(1) {
        return Ok(());
    }
    Err(if probe.model { Reason::NotAvailable } else { Reason::ModelMissing })
}

static SUPPORT: OnceLock<Result<(), Reason>> = OnceLock::new();

pub(crate) fn probed(probe: &Probe) -> String {
    let support = support_of(probe);
    let _ = SUPPORT.set(support);
    watch_update();
    let version = version();
    format!(
        "DLSS Ray Reconstruction: {} (SuperSamplingDenoising.Available {:?}, NeedsUpdatedDriver {:?}, MinDriverVersion {:?}.{:?}, \
         FeatureInitResult {:?}; model {}{})",
        match support {
            Ok(()) => "offered by NGX",
            Err(reason) => reason.english(),
        },
        probe.available,
        probe.needs_driver,
        probe.min_driver[0],
        probe.min_driver[1],
        probe.init_result,
        model_path(),
        version.map_or_else(|| " not there".to_owned(), |v| format!(" {v}")),
    )
}

fn support() -> Result<(), Reason> {
    SUPPORT.get().copied().unwrap_or(Err(Reason::NoDlss))
}

pub(crate) fn model_path() -> String {
    match std::env::var("KELVAROQ_DLSS_PATH").ok().filter(|p| !p.trim().is_empty()) {
        Some(folder) => format!(r"{}\nvngx_dlssd.dll", folder.trim_end_matches('\\')),
        None => std::env::current_exe()
            .map(|exe| exe.with_file_name("nvngx_dlssd.dll").to_string_lossy().into_owned())
            .unwrap_or_else(|_| "nvngx_dlssd.dll".to_owned()),
    }
}

pub(crate) fn model_there() -> bool {
    std::path::Path::new(&model_path()).is_file()
}

pub fn version() -> Option<String> {
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    VERSION
        .get_or_init(|| crate::diag::overlays::file_version(&model_path()).map(|v| v.strip_suffix(".0").unwrap_or(&v).to_owned()))
        .clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Conditions {
    pub(crate) switch: Switch,
    pub(crate) setting: bool,
    pub(crate) support: Result<(), Reason>,
    pub(crate) dlss: bool,
    pub(crate) rt: bool,
    pub(crate) hdr: bool,
    pub(crate) shared_pool: bool,
    pub(crate) early_guides: bool,
    pub(crate) stopped: Option<Reason>,
}

pub(crate) fn decide(c: &Conditions) -> Result<(), Reason> {
    match c.switch {
        Switch::Off => return Err(Reason::OffByEnv),
        Switch::Auto if !c.setting => return Err(Reason::OffByPlayer),
        _ => {}
    }
    c.support?;
    if !c.dlss {
        return Err(Reason::UpscalerNotDlss);
    }
    if !c.rt {
        return Err(Reason::RtOff);
    }
    if c.shared_pool && !c.early_guides {
        return Err(Reason::CardMemory);
    }
    if !c.hdr {
        return Err(Reason::NotHdr);
    }
    c.stopped.map_or(Ok(()), Err)
}

const MODEL_BYTES_PER_PIXEL: u64 = 70;
const RESERVE: u64 = 512 << 20;

pub(crate) fn footprint(render: [u32; 2], output: [u32; 2]) -> u64 {
    let pixels = |s: [u32; 2]| u64::from(s[0]) * u64::from(s[1]);
    pixels(render) * 8 * 3 + pixels(output) * MODEL_BYTES_PER_PIXEL
}

pub(crate) fn has_room(figures: Option<(u64, u64)>, need: u64) -> bool {
    figures.is_none_or(|(budget, used)| budget.saturating_sub(used) >= need.saturating_add(RESERVE))
}

fn card_figures() -> Option<(u64, u64)> {
    crate::memory::card_budget::figures().map(|f| (f.budget, f.used))
}

pub(crate) fn keeps_spare(bytes: u64) -> bool {
    has_room(card_figures(), bytes)
}

static SHORT_AT: AtomicU64 = AtomicU64::new(0);

static HDR: AtomicU8 = AtomicU8::new(0);

static ENDED: Mutex<Option<(Reason, String)>> = Mutex::new(None);

pub(crate) fn end_for_the_run(reason: Reason, detail: &str) {
    debug_assert!(reason.for_the_run());
    let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    if ended.is_none() {
        tracing::warn!(reason = reason.word(), detail, "DLSS Ray Reconstruction: {} DLSS Super Resolution answers.", reason.english());
        *ended = Some((reason, detail.to_owned()));
    }
    drop(ended);
    watch_update();
}

fn ended() -> Option<Reason> {
    ENDED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(r, _)| *r)
}

fn conditions(dlss: bool, hdr: bool, paused: bool) -> Conditions {
    let follow = if paused { FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).paused(crate::submission::frame::current()) } else { None };
    Conditions {
        switch: switch(),
        setting: setting(),
        support: support(),
        dlss,
        rt: matches!(crate::raytracing::structures::standing(), crate::raytracing::structures::Standing::On),
        hdr,
        shared_pool: crate::memory::card_budget::share_pool(),
        early_guides: early_guides_on(),
        stopped: ended().or(follow),
    }
}

static WATCH: AtomicBool = AtomicBool::new(false);

fn watch_update() {
    WATCH.store(asked() && support().is_ok() && ended().is_none(), Relaxed);
}

pub(crate) fn early_guides_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_early(std::env::var("KELVAROQ_RR_EARLY_GUIDES").ok().as_deref());
        tracing::info!(
            "DLSS Ray Reconstruction: KELVAROQ_RR_EARLY_GUIDES={} (guides made before a shared alias pool hands the G-buffer's \
             pages on)",
            u8::from(on)
        );
        on
    })
}

pub(crate) fn parse_early(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(crate) fn guides_ahead_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_ahead(std::env::var("KELVAROQ_RR_GUIDES_AHEAD").ok().as_deref());
        tracing::info!(
            "DLSS Ray Reconstruction: KELVAROQ_RR_GUIDES_AHEAD={} (guides made at the submission of the dispatch's list, from \
             the G-buffer's layouts there)",
            u8::from(on)
        );
        on
    })
}

pub(crate) fn parse_ahead(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Where {
    Here,
    Ahead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AtDispatch {
    pub(crate) named: Option<u32>,
    pub(crate) submitted: u32,
    pub(crate) written: bool,
}

pub(crate) fn read_of(targets: &[AtDispatch; 3], ahead: bool) -> Option<Where> {
    if ahead && targets.iter().all(|t| t.named.is_none() && !t.written) {
        return Some(Where::Ahead);
    }
    let readable = |t: &AtDispatch| {
        crate::submission::barriers::layout_permits(t.named.unwrap_or(t.submitted), crate::submission::barriers::ACCESS_SHADER_RESOURCE)
    };
    targets.iter().all(readable).then_some(Where::Here)
}

fn first_layout(copy: &crate::textures::resource::HostTexture) -> u32 {
    let shape = copy.shape();
    copy.layouts()
        .into_iter()
        .find(|&(sub, _)| crate::host::range_names(sub, shape, 0))
        .map_or(crate::submission::barriers::LAYOUT_COMMON, |(_, layout)| layout)
}

fn at_dispatch(list: &crate::host::HostList, copy: &Arc<crate::textures::resource::HostTexture>) -> AtDispatch {
    let shape = copy.shape();
    let named = list.stated_of(copy).into_iter().rev().find(|&(sub, _)| crate::host::range_names(sub, shape, 0)).map(|(_, layout)| layout);
    AtDispatch { named, submitted: first_layout(copy), written: list.written(copy) }
}

pub(crate) struct Ahead {
    list: u64,
    sources: guides::Sources,
    render: [u32; 2],
    matrices: Matrices,
    guides: [windows::Win32::Graphics::Direct3D12::ID3D12Resource; 3],
}

unsafe impl Send for Ahead {}

static ASKED_AHEAD: Mutex<Vec<Ahead>> = Mutex::new(Vec::new());
const AHEAD_MOST: usize = 8;
static AHEAD_ANY: AtomicBool = AtomicBool::new(false);

fn ask_ahead(ahead: Ahead) {
    let mut asked = ASKED_AHEAD.lock().unwrap_or_else(|e| e.into_inner());
    asked.retain(|a| a.list != ahead.list);
    if asked.len() >= AHEAD_MOST {
        asked.remove(0);
    }
    asked.push(ahead);
    AHEAD_ANY.store(true, Relaxed);
}

pub(crate) fn ahead_of(list: u64) -> Option<Ahead> {
    if !AHEAD_ANY.load(Relaxed) {
        return None;
    }
    let mut asked = ASKED_AHEAD.lock().unwrap_or_else(|e| e.into_inner());
    let at = asked.iter().position(|a| a.list == list)?;
    let ahead = asked.remove(at);
    AHEAD_ANY.store(!asked.is_empty(), Relaxed);
    Some(ahead)
}

pub(crate) fn record_ahead(l: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList, ahead: &Ahead) -> bool {
    use crate::submission::barriers::{ACCESS_SHADER_RESOURCE, LAYOUT_UNDEFINED, bracket, record_textures};
    if ahead.sources.textures.iter().any(|copy| first_layout(copy) == LAYOUT_UNDEFINED) {
        COUNTS[AHEAD_MISSED].fetch_add(1, Relaxed);
        return false;
    }
    let (mut there, mut back) = (Vec::new(), Vec::new());
    for copy in &ahead.sources.textures {
        let (to, from) = bracket(copy, ACCESS_SHADER_RESOURCE);
        there.extend(to);
        back.extend(from);
    }
    record_textures(l, &there);
    let made = guides::record_on(l, &ahead.sources, ahead.render, &ahead.matrices, false, &ahead.guides);
    record_textures(l, &back);
    if let Err(why) = &made {
        COUNTS[AHEAD_MISSED].fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(why = why.as_str(), "DLSS Ray Reconstruction: the guides' pass at the submission could not be recorded (said once)");
        }
    }
    made.is_ok()
}

pub(crate) fn early_armed() -> bool {
    WATCH.load(Relaxed) && early_guides_on() && crate::memory::card_budget::share_pool()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub(crate) depth: usize,
    pub(crate) render: [u32; 2],
    pub(crate) planes: [f32; 2],
    pub(crate) fov: f32,
    pub(crate) depth_inverted: bool,
}

static LAST_GEOMETRY: Mutex<Option<Geometry>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Early {
    pub(crate) bound: u64,
    pub(crate) render: [u32; 2],
    pub(crate) matrices: Matrices,
}

static EARLY_MADE: Mutex<Option<Early>> = Mutex::new(None);

pub(crate) fn early_serves(early: &Early, bound: u64, render: [u32; 2], at_dispatch: u64) -> bool {
    early.bound == bound && early.render == render && fresh(bound, at_dispatch)
}

pub(crate) fn hands_on_gbuffer(discarded: &[usize], targets: &[usize; 3], bound: u64, at_dispatch: u64, made: Option<u64>) -> bool {
    fresh(bound, at_dispatch) && made != Some(bound) && discarded.iter().any(|d| targets.contains(d))
}

pub(crate) fn before_discard(list: &crate::host::HostList, state: &mut crate::submission::draw::State, count: u32, groups: *const u8) {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    let mut discarded = Vec::new();
    crate::submission::barriers::undefined_entries(count, groups, &mut discarded);
    if discarded.is_empty() {
        return;
    }
    let Some(geometry) = *LAST_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) else { return };
    let made = (*EARLY_MADE.lock().unwrap_or_else(|e| e.into_inner())).map(|e| e.bound);
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let candidates: Vec<Candidate> = seen.iter().map(|s| s.candidate).collect();
    let now = crate::submission::frame::current();
    let Some(at) = pick(&candidates, geometry.depth, geometry.render, now, EPOCH.load(Relaxed)) else { return };
    let s = &seen[at];
    if !hands_on_gbuffer(&discarded, &s.targets, s.bound, BOUND_AT_DISPATCH.load(Relaxed), made) {
        return;
    }
    for copy in &s.copies {
        let layout = list.layout_here(copy, 0);
        if !crate::submission::barriers::layout_permits(layout, crate::submission::barriers::ACCESS_SHADER_RESOURCE) {
            COUNTS[NOT_READABLE].fetch_add(1, Relaxed);
            return;
        }
    }
    let camera = crate::presentation::framegen::dlssfg::camera_now()
        .and_then(|c| matrices(&c, geometry.planes, geometry.fov, geometry.depth_inverted));
    let Some(m) = camera else {
        COUNTS[NO_CAMERA].fetch_add(1, Relaxed);
        return;
    };
    for (target, copy) in s.targets.iter().zip(&s.copies) {
        list.uses(*target as This, copy, NON_PIXEL_SHADER_RESOURCE);
    }
    let sources = guides::Sources { textures: s.copies.clone() };
    let bound = s.bound;
    drop(seen);
    match guides::record(list, state, &sources, geometry.render, &m, false) {
        Ok(_) => {
            *EARLY_MADE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Early { bound, render: geometry.render, matrices: m });
            COUNTS[EARLY].fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!(
                    size = format_args!("{}x{}", geometry.render[0], geometry.render[1]),
                    "DLSS Ray Reconstruction: guides made before the shared alias pool hands the G-buffer's pages on (said once)"
                );
            }
        }
        Err(why) => end_for_the_run(Reason::GuidesFailed, &why),
    }
}

fn early_for(d: &Dispatch) -> Option<Early> {
    let early = (*EARLY_MADE.lock().unwrap_or_else(|e| e.into_inner()))?;
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let candidates: Vec<Candidate> = seen.iter().map(|s| s.candidate).collect();
    let now = crate::submission::frame::current();
    let at = pick(&candidates, d.depth as usize, d.render, now, EPOCH.load(Relaxed))?;
    early_serves(&early, seen[at].bound, d.render, BOUND_AT_DISPATCH.load(Relaxed)).then_some(early)
}

pub(crate) const GBUFFER_FORMATS: [u32; 6] = [29, 28, 28, 28, 34, 28];

pub(crate) fn is_gbuffer(formats: &[u32], depth: bool) -> bool {
    depth && formats == GBUFFER_FORMATS
}

const RECENT: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) depth: usize,
    pub(crate) size: [u32; 2],
    pub(crate) frame: u64,
    pub(crate) epoch: u64,
}

pub(crate) fn pick(candidates: &[Candidate], depth: usize, render: [u32; 2], now: u64, epoch: u64) -> Option<usize> {
    let fits = |c: &Candidate| {
        c.epoch == epoch && now.saturating_sub(c.frame) <= RECENT && c.size[0] >= render[0] && c.size[1] >= render[1]
    };
    let area = |c: &Candidate| u64::from(c.size[0]) * u64::from(c.size[1]);
    let own = candidates.iter().enumerate().filter(|&(_, c)| fits(c) && c.depth == depth).max_by_key(|&(_, c)| c.frame);
    own.or_else(|| candidates.iter().enumerate().filter(|&(_, c)| fits(c)).max_by_key(|&(_, c)| (area(c), c.frame)))
        .map(|(i, _)| i)
}

struct Seen {
    candidate: Candidate,
    bound: u64,
    targets: [usize; 3],
    copies: [Arc<crate::textures::resource::HostTexture>; 3],
}

static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
const SEEN_MOST: usize = 4;
static EPOCH: AtomicU64 = AtomicU64::new(0);
static BOUND: AtomicU64 = AtomicU64::new(0);
static BOUND_AT_DISPATCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn fresh(bound: u64, at_dispatch: u64) -> bool {
    bound > at_dispatch
}

pub(crate) fn targets_set(views: &[crate::submission::descriptor::RtvRecord], depth: Option<&crate::submission::descriptor::RtvRecord>) {
    if views.len() != GBUFFER_FORMATS.len() || !(WATCH.load(Relaxed) || super::regeneration::watching()) {
        return;
    }
    let Some(depth) = depth else { return };
    let formats: Vec<u32> = views.iter().map(|v| v.desc().map_or(0, |d| d.Format.0 as u32)).collect();
    if !is_gbuffer(&formats, true) {
        return;
    }
    let targets = [views[0].resource, views[1].resource, views[2].resource];
    let copies = targets.map(crate::textures::resource::host_copy_made);
    let [Some(c0), Some(c1), Some(c2)] = copies else { return };
    let desc = unsafe { c0.texture.GetDesc() };
    let candidate = Candidate {
        depth: depth.resource as usize,
        size: [desc.Width as u32, desc.Height],
        frame: crate::submission::frame::current(),
        epoch: EPOCH.load(Relaxed),
    };
    let targets = targets.map(|t| t as usize);
    let bound = BOUND.fetch_add(1, Relaxed) + 1;
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = seen.iter_mut().find(|s| s.targets == targets && s.candidate.depth == candidate.depth) {
        s.candidate = candidate;
        s.bound = bound;
        return;
    }
    if seen.len() >= SEEN_MOST
        && let Some(oldest) = seen.iter().enumerate().min_by_key(|(_, s)| s.candidate.frame).map(|(i, _)| i)
    {
        seen.swap_remove(oldest);
    }
    let first = seen.is_empty();
    seen.push(Seen { candidate, bound, targets, copies: [c0, c1, c2] });
    if first {
        tracing::info!(
            size = format_args!("{}x{}", candidate.size[0], candidate.size[1]),
            "DLSS Ray Reconstruction: the title's G-buffer is bound (six targets and a depth target)"
        );
    }
}

pub(crate) fn forget() {
    EPOCH.fetch_add(1, Relaxed);
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *EARLY_MADE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    camera::clear_history();
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matrices {
    pub(crate) world_to_view: [[f32; 4]; 4],
    pub(crate) view_to_clip: [[f32; 4]; 4],
    pub(crate) right: [f32; 3],
    pub(crate) up: [f32; 3],
    pub(crate) forward: [f32; 3],
}

pub(crate) fn matrices(camera: &Camera, planes: [f32; 2], fov: f32, inverted: bool) -> Option<Matrices> {
    let m = camera.matrix;
    let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
    let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    if ![right, up, back, at].iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
    let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
    if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
        return None;
    }
    let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
    let vertical = f64::from(camera.fov_degrees).to_radians();
    let aspect = f64::from(camera.aspect);
    if !(near > 0.0 && far > near && far.is_finite() && vertical > 0.01 && vertical < 3.1 && aspect > 0.1 && aspect < 10.0) {
        return None;
    }
    let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
    if !(close(near, least) && close(far, most) && close(vertical, f64::from(fov))) {
        return None;
    }
    let world_to_view = [
        [right[0], up[0], back[0], 0.0],
        [right[1], up[1], back[1], 0.0],
        [right[2], up[2], back[2], 0.0],
        [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
    ];
    let half = (vertical / 2.0).tan();
    let (sx, sy) = (1.0 / (half * aspect), 1.0 / half);
    let (a, b) =
        if inverted { (near / (far - near), near * far / (far - near)) } else { (far / (near - far), near * far / (near - far)) };
    let view_to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
    let single = |m: [[f64; 4]; 4]| m.map(|row| row.map(|v| v as f32));
    let scaled = |v: [f64; 3], s: f64| v.map(|c| (c * s) as f32);
    Some(Matrices {
        world_to_view: single(world_to_view),
        view_to_clip: single(view_to_clip),
        right: scaled(right, half * aspect),
        up: scaled(up, half),
        forward: scaled(back, -1.0),
    })
}

const STALE_MOST: u32 = 8;
const PAUSE_FRAMES: u64 = 240;
const HAND_OVERS_MOST: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Fresh,
    Stale,
    Super,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Follow {
    missing: u32,
    cause: Option<Reason>,
    until: u64,
    hand_overs: u32,
}

impl Follow {
    pub(crate) fn step(&mut self, found: bool, cause: Reason, running: bool, kept: bool, now: u64) -> Step {
        if self.waits(now) {
            return Step::Super;
        }
        if found {
            self.missing = 0;
            self.cause = None;
            return Step::Fresh;
        }
        self.missing = self.missing.saturating_add(1);
        self.cause = Some(cause);
        if running && kept && self.missing <= STALE_MOST {
            return Step::Stale;
        }
        if running {
            self.hand_overs += 1;
            self.until = now + PAUSE_FRAMES;
        }
        Step::Super
    }

    pub(crate) fn waits(&self, now: u64) -> bool {
        self.hand_overs > HAND_OVERS_MOST || now < self.until
    }

    pub(crate) fn paused(&self, now: u64) -> Option<Reason> {
        (self.waits(now) || self.missing > STALE_MOST).then(|| self.cause.unwrap_or(Reason::GuidesMissing))
    }

    fn forgive(&mut self) {
        *self = Follow::default();
    }
}

static FOLLOW: Mutex<Follow> = Mutex::new(Follow {
    missing: 0,
    cause: None,
    until: 0,
    hand_overs: 0,
});

pub(crate) struct Ready {
    pub(crate) step: Step,
    pub(crate) diffuse: *mut std::ffi::c_void,
    pub(crate) specular: *mut std::ffi::c_void,
    pub(crate) normals: *mut std::ffi::c_void,
    pub(crate) matrices: Box<[[[f32; 4]; 4]; 2]>,
}

pub(crate) struct Dispatch {
    pub(crate) depth: This,
    pub(crate) render: [u32; 2],
    pub(crate) output: [u32; 2],
    pub(crate) planes: [f32; 2],
    pub(crate) fov: f32,
    pub(crate) depth_inverted: bool,
    pub(crate) hdr: bool,
    pub(crate) running: bool,
}

static LAST_MATRICES: Mutex<Option<Matrices>> = Mutex::new(None);

static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
const FRESH: usize = 0;
const STALE: usize = 1;
const SUPER: usize = 2;
const NO_CAMERA: usize = 3;
const NO_GBUFFER: usize = 4;
const NOT_READABLE: usize = 5;
const NOT_REBOUND: usize = 6;
const EARLY: usize = 7;
const AHEAD: usize = 8;
const AHEAD_MISSED: usize = 9;
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static LAST_EVALUATED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn ready(
    list: &crate::host::HostList,
    state: &mut crate::submission::draw::State,
    d: &Dispatch,
) -> Result<Ready, Reason> {
    HDR.store(if d.hdr { 2 } else { 1 }, Relaxed);
    decide(&conditions(true, d.hdr, false))?;
    let now = crate::submission::frame::current();
    let follow = *FOLLOW.lock().unwrap_or_else(|e| e.into_inner());
    if follow.waits(now) {
        COUNTS[SUPER].fetch_add(1, Relaxed);
        count_line();
        return Err(follow.cause.unwrap_or(Reason::GuidesMissing));
    }
    if !d.running && !has_room(card_figures(), footprint(d.render, d.output)) {
        if SHORT_AT.swap(now.max(1), Relaxed) == 0 {
            tracing::info!(
                need_mb = footprint(d.render, d.output) >> 20,
                reserve_mb = RESERVE >> 20,
                "DLSS Ray Reconstruction: held back, the card has not the room for it and the reserve (said once)"
            );
        }
        return Err(Reason::CardMemory);
    }
    *LAST_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) = Some(Geometry {
        depth: d.depth as usize,
        render: d.render,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
    });
    let early = if early_guides_on() { early_for(d) } else { None };
    let camera = if early.is_some() {
        None
    } else {
        crate::presentation::framegen::dlssfg::camera_now().and_then(|c| matrices(&c, d.planes, d.fov, d.depth_inverted))
    };
    if early.is_none() && camera.is_none() {
        COUNTS[NO_CAMERA].fetch_add(1, Relaxed);
    }
    let found = camera.and_then(|m| sources(list, d, false).map(|s| (m, s)));
    BOUND_AT_DISPATCH.store(BOUND.load(Relaxed), Relaxed);
    let cause = if early.is_none() && camera.is_none() { Reason::NoCamera } else { Reason::GuidesMissing };
    let kept = guides::kept(d.render);
    let continuing = camera::continuing(d.running);
    let step = FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).step(found.is_some() || early.is_some(), cause, continuing, kept, now);
    let made = match (step, early, found) {
        (Step::Fresh, Some(early), _) => {
            *LAST_MATRICES.lock().unwrap_or_else(|e| e.into_inner()) = Some(early.matrices);
            guides::last(list, d.render).map(|made| (made, early.matrices))
        }
        (Step::Fresh, None, Some((matrices, (sources, Where::Here)))) => match guides::record(list, state, &sources, d.render, &matrices, false) {
            Ok(made) => {
                *LAST_MATRICES.lock().unwrap_or_else(|e| e.into_inner()) = Some(matrices);
                Some((made.each_ref().map(windows::core::Interface::as_raw), matrices))
            }
            Err(why) => {
                end_for_the_run(Reason::GuidesFailed, &why);
                None
            }
        },
        (Step::Fresh, None, Some((matrices, (sources, Where::Ahead)))) => match guides::reserve(list, d.render) {
            Ok(made) => {
                *LAST_MATRICES.lock().unwrap_or_else(|e| e.into_inner()) = Some(matrices);
                COUNTS[AHEAD].fetch_add(1, Relaxed);
                let raw = made.each_ref().map(windows::core::Interface::as_raw);
                ask_ahead(Ahead { list: list.id(), sources, render: d.render, matrices, guides: made });
                Some((raw, matrices))
            }
            Err(why) => {
                end_for_the_run(Reason::GuidesFailed, &why);
                None
            }
        },
        (Step::Stale, _, _) => {
            let last = *LAST_MATRICES.lock().unwrap_or_else(|e| e.into_inner());
            guides::last(list, d.render).zip(last)
        }
        _ => None,
    };
    COUNTS[match (step, made.is_some()) {
        (Step::Fresh, true) => FRESH,
        (Step::Stale, true) => STALE,
        _ => SUPER,
    }]
    .fetch_add(1, Relaxed);
    count_line();
    let (made, matrices) = made.ok_or(if step == Step::Fresh { Reason::GuidesFailed } else { cause })?;
    Ok(Ready {
        step,
        diffuse: made[0],
        specular: made[1],
        normals: made[2],
        matrices: Box::new([matrices.world_to_view, matrices.view_to_clip]),
    })
}

pub(super) fn prepare_regeneration_guides(size: [u32; 2]) -> Result<(), String> {
    guides::prepare(size)
}

fn current_surface(c: &Candidate, d: &Dispatch, now: u64) -> bool {
    c.depth == d.depth as usize && c.frame == now && c.size == d.render
}

pub(super) fn has_regeneration_sources(d: &Dispatch) -> bool {
    let now = crate::submission::frame::current();
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.iter().any(|s| current_surface(&s.candidate, d, now) && s.candidate.epoch == EPOCH.load(Relaxed))
}

pub(super) fn regeneration_guides(
    list: &crate::host::HostList,
    state: &mut crate::submission::draw::State,
    d: &Dispatch,
    matrices: &Matrices,
) -> Option<[windows::Win32::Graphics::Direct3D12::ID3D12Resource; 3]> {
    let (sources, _) = sources(list, d, true)?;
    BOUND_AT_DISPATCH.store(BOUND.load(Relaxed), Relaxed);
    guides::record(list, state, &sources, d.render, matrices, true).ok()
}

fn sources(list: &crate::host::HostList, d: &Dispatch, exact: bool) -> Option<(guides::Sources, Where)> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let candidates: Vec<Candidate> = seen.iter().map(|s| s.candidate).collect();
    let now = crate::submission::frame::current();
    let Some(at) = pick(&candidates, d.depth as usize, d.render, now, EPOCH.load(Relaxed)) else {
        COUNTS[NO_GBUFFER].fetch_add(1, Relaxed);
        return None;
    };
    let s = &seen[at];
    if exact && !current_surface(&s.candidate, d, now) {
        return None;
    }
    if !fresh(s.bound, BOUND_AT_DISPATCH.load(Relaxed)) {
        COUNTS[NOT_REBOUND].fetch_add(1, Relaxed);
        return None;
    }
    let at = s.copies.each_ref().map(|copy| at_dispatch(list, copy));
    let ahead = !exact && guides_ahead_on() && s.copies.iter().all(|copy| copy.rest().is_none());
    let Some(place) = read_of(&at, ahead) else {
        COUNTS[NOT_READABLE].fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !exact && !SAID.swap(true, Relaxed) {
            let layout = at
                .iter()
                .map(|t| t.named.unwrap_or(t.submitted))
                .find(|&l| !crate::submission::barriers::layout_permits(l, crate::submission::barriers::ACCESS_SHADER_RESOURCE))
                .unwrap_or_default();
            tracing::info!(
                layout,
                named_by_the_list = at.iter().any(|t| t.named.is_some()),
                written_by_the_list = at.iter().any(|t| t.written),
                "DLSS Ray Reconstruction: a G-buffer target is not readable at the dispatch (its layout there); the last \
                 guides stand in, then Super Resolution (said once)"
            );
        }
        return None;
    };
    let matched = if s.candidate.depth == d.depth as usize { "the dispatch's depth target" } else { "its size alone" };
    static MATCHED: AtomicBool = AtomicBool::new(false);
    if !MATCHED.swap(true, Relaxed) {
        tracing::info!(matched, "Reconstruction guides: G-buffer identified");
    }
    for (target, copy) in s.targets.iter().zip(&s.copies) {
        list.uses(*target as This, copy, NON_PIXEL_SHADER_RESOURCE);
    }
    Some((guides::Sources { textures: s.copies.clone() }, place))
}

pub(crate) fn evaluated(ok: bool, result: u32) {
    if ok {
        EVALUATED.fetch_add(1, Relaxed);
        LAST_EVALUATED.store(crate::submission::frame::current().max(1), Relaxed);
    } else {
        end_for_the_run(Reason::EvaluateFailed, &format!("NGX's result {result:#x}"));
    }
}

pub(crate) fn refused(result: u32) {
    end_for_the_run(Reason::CreateFailed, &format!("NGX's result {result:#x}"));
}

pub(crate) fn preset() -> u32 {
    PRESET_DEFAULT
}

pub(crate) fn show(list: &crate::host::HostList, state: &mut crate::submission::draw::State, output: *mut std::ffi::c_void, render: [u32; 2], upscale: [u32; 2]) {
    guides::show(list, state, output, render, upscale);
}

fn count_line() {
    static SINCE: AtomicU64 = AtomicU64::new(0);
    if SINCE.fetch_add(1, Relaxed) + 1 < 600 {
        return;
    }
    SINCE.store(0, Relaxed);
    let [fresh, stale, sr, camera, gbuffer, layout, rebound, early, ahead, ahead_missed] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    tracing::info!(
        fresh,
        stale,
        super_resolution = sr,
        no_camera = camera,
        no_gbuffer = gbuffer,
        not_readable = layout,
        not_drawn_again = rebound,
        made_before_the_pages_went = early,
        made_at_the_submission = ahead,
        not_made_at_the_submission = ahead_missed,
        evaluated = EVALUATED.load(Relaxed),
        "DLSS Ray Reconstruction: its last dispatches (fresh guides, the last guides, handed to Super Resolution; guides \
         missing for the camera, no G-buffer bound, a G-buffer target not readable, the surfaces not drawn again since the \
         dispatch before; guides made before the shared alias pool handed the G-buffer's pages on; fresh guides made right \
         before the dispatch's list at its submission, and those its submission could not make; evaluations since the start)"
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub setting: bool,
    pub switch: Switch,
    pub available: bool,
    pub running: bool,
    pub reason: Reason,
    pub version: Option<String>,
    pub preset: &'static str,
}

const RUNNING_FRAMES: u64 = 120;

pub fn report() -> Report {
    let last = LAST_EVALUATED.load(Relaxed);
    let running = last != 0 && crate::submission::frame::current().saturating_sub(last) <= RUNNING_FRAMES;
    let dlss = crate::presentation::upscale::dlss::upscaler() == crate::presentation::upscale::dlss::DLSS;
    let hdr = HDR.load(Relaxed) != 1;
    let short = SHORT_AT.load(Relaxed);
    let held_back = short != 0 && crate::submission::frame::current().saturating_sub(short) <= RUNNING_FRAMES;
    let reason = match decide(&conditions(dlss, hdr, true)) {
        _ if running => Reason::On,
        Ok(()) if held_back => Reason::CardMemory,
        Ok(()) => Reason::Waiting,
        Err(reason) => reason,
    };
    Report {
        setting: setting(),
        switch: switch(),
        available: support().is_ok(),
        running,
        reason,
        version: version(),
        preset: "default",
    }
}

pub fn locked() -> Option<Reason> {
    let dlss = crate::presentation::upscale::dlss::upscaler() == crate::presentation::upscale::dlss::DLSS;
    let c = Conditions { switch: Switch::On, ..conditions(dlss, HDR.load(Relaxed) != 1, false) };
    match decide(&c) {
        Ok(()) | Err(Reason::NoCamera | Reason::GuidesMissing) => None,
        Err(reason) => Some(reason),
    }
}
