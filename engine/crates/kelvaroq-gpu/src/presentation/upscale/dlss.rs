// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod history;
pub(super) mod lighting;
mod mask;
mod road_moire;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

use crate::device::console::Console;
use crate::device::object::This;
use crate::presentation::framegen::offer::{self, Tier};

pub mod title_sizes;
mod inputs;
mod quality_lod;

pub(crate) use quality_lod::sampler_bias;
mod series_s;

pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let native = unhooked_native(
            LAUNCHER_PRESET.get().is_some(),
            ASKED_UPSCALER.load(Relaxed),
            crate::presentation::framegen::dlssfg::requested(),
        );
        NATIVE_AT_START.store(native, Relaxed);
        !native && std::env::var("KELVAROQ_UPSCALER").map_or(true, |v| !v.trim().eq_ignore_ascii_case("off"))
    })
}

fn unhooked_native(launcher: bool, asked: u32, frame_generation: bool) -> bool {
    launcher && asked == OWN && !frame_generation
}

static NATIVE_AT_START: AtomicBool = AtomicBool::new(false);

pub fn native_at_start() -> bool {
    NATIVE_AT_START.load(Relaxed)
}

pub const OWN: u32 = 0;
pub const DLSS: u32 = 1;
pub const FSR: u32 = 2;
pub const XESS: u32 = 3;
const DEFAULT: u32 = u32::MAX;
const NIS: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeriesSFallback {
    Spatial,
    Taau,
    Console,
}

pub fn series_s_fallback() -> SeriesSFallback {
    static FALLBACK: OnceLock<SeriesSFallback> = OnceLock::new();
    *FALLBACK.get_or_init(|| match std::env::var("KELVAROQ_S_FALLBACK") {
        Ok(v) => match v.trim().to_ascii_lowercase().as_str() {
            "" | "nis" => SeriesSFallback::Spatial,
            "taau" => SeriesSFallback::Taau,
            "console" => SeriesSFallback::Console,
            other => {
                tracing::warn!("upscaler: KELVAROQ_S_FALLBACK={other} is none of nis, taau, console: nis is taken");
                SeriesSFallback::Spatial
            }
        },
        Err(_) => SeriesSFallback::Spatial,
    })
}

static SPATIAL: AtomicBool = AtomicBool::new(false);

pub fn answer_with_spatial() {
    SPATIAL.store(true, Relaxed);
}

static ASKED_UPSCALER: AtomicU32 = AtomicU32::new(DEFAULT);
static ASKED_SCALE: AtomicU32 = AtomicU32::new(0x3F00_0000);

static CUSTOM: AtomicBool = AtomicBool::new(false);
static CUSTOM_SCALE: AtomicU32 = AtomicU32::new(0x3F40_0000);

static TAKEN: AtomicU64 = AtomicU64::new(NOT_TAKEN);
const NOT_TAKEN: u64 = u64::MAX;
const UPSCALER_SHIFT: u32 = 32;

static MISSING: [OnceLock<String>; 3] = [const { OnceLock::new() }; 3];

static RESET_REQUEST: AtomicUsize = AtomicUsize::new(0);

static RENDER_THREAD: AtomicBool = AtomicBool::new(false);

static NOT_USED: OnceLock<String> = OnceLock::new();

const GRID: i32 = 16;

fn grid() -> i32 {
    static ON: OnceLock<i32> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("KELVAROQ_RENDER_GRID").ok().as_deref().map(str::trim) {
        Some("16") => {
            tracing::info!("upscaler: the render size's sides are put on a grid of {GRID} (KELVAROQ_RENDER_GRID=16)");
            GRID
        }
        _ => 1,
    })
}

fn ready(upscaler: u32) -> bool {
    match upscaler {
        DLSS => NGX.get().is_some(),
        FSR => crate::presentation::upscale::fsr::ready(),
        XESS => crate::presentation::upscale::xess::ready(),
        _ => true,
    }
}

pub fn unavailable(upscaler: u32) -> Option<&'static str> {
    if let Some(why) = NOT_USED.get() { return Some(why); }
    if ready(upscaler) { return None; }
    upscaler.checked_sub(1).and_then(|n| MISSING.get(n as usize))
        .map(|slot| slot.get().map_or("Upscaler runtime unavailable", String::as_str))
}

fn name(upscaler: u32) -> &'static str {
    match upscaler {
        DLSS => "DLSS",
        FSR => "FSR",
        XESS => "XeSS",
        NIS => "NVIDIA Image Scaling",
        _ => "the title's own",
    }
}

fn pack_choice(choice: u32, scale: u32) -> u64 {
    u64::from(scale) | u64::from(choice) << UPSCALER_SHIFT
}

fn selection(taken: u64) -> u32 {
    (taken >> UPSCALER_SHIFT) as u32
}

fn upscaler_of(taken: u64) -> u32 {
    match selection(taken) {
        series_s::TAA | title_sizes::TRACKED => OWN,
        upscaler => upscaler,
    }
}

fn answer(asked: u32, dlss: bool, fsr: bool, xess: bool, generating: bool) -> (u32, bool) {
    let ready = |u: u32| match u {
        DLSS => dlss,
        FSR => fsr,
        XESS => xess,
        _ => true,
    };
    let first = [DLSS, FSR].into_iter().find(|&u| ready(u));
    match asked {
        DEFAULT => (first.unwrap_or(OWN), false),
        OWN if generating => first.map_or((OWN, false), |u| (u, true)),
        u if ready(u) => (u, false),
        _ => (OWN, false),
    }
}

fn answered() -> (u32, bool) {
    let (upscaler, in_place) = answer(
        ASKED_UPSCALER.load(Relaxed),
        ready(DLSS),
        ready(FSR),
        ready(XESS),
        crate::presentation::framegen::dlssfg::will_generate(),
    );
    if title_aa_keeps(upscaler) {
        return (title_sizes::choice(), false);
    }
    (series_s::requested(upscaler), in_place)
}

fn generating() -> bool {
    crate::presentation::framegen::dlssfg::will_generate()
        || crate::presentation::framegen::xefg::asked()
}

fn pick_told(
    console: Console,
    picked: u32,
    upscaler: u32,
    part: f32,
    own_part: f32,
    generating: bool,
    switch: TitleAa,
) -> u32 {
    if picked == 6
        && upscaler != OWN
        && !keeps_title_aa(console, upscaler, part, own_part, generating, switch)
    {
        7
    } else {
        picked
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleAa {
    Off,
    Auto,
    On,
}

impl TitleAa {
    fn word(self) -> &'static str {
        match self {
            TitleAa::Off => "0",
            TitleAa::Auto => "auto",
            TitleAa::On => "1",
        }
    }
}

fn keeps_title_aa(
    console: Console,
    upscaler: u32,
    part: f32,
    own_part: f32,
    generating: bool,
    switch: TitleAa,
) -> bool {
    let replaced = match switch {
        TitleAa::Off => false,
        TitleAa::Auto => upscaler == DLSS,
        TitleAa::On => matches!(upscaler, DLSS | FSR | XESS),
    };
    replaced && console == Console::SeriesX && part >= 1.0 && own_part >= 1.0 && !generating
}

fn parse_title_aa(value: Option<&str>) -> Option<TitleAa> {
    match value.map(str::trim) {
        None | Some("") => Some(TitleAa::Auto),
        Some(v) if v.eq_ignore_ascii_case("auto") => Some(TitleAa::Auto),
        Some("1") => Some(TitleAa::On),
        Some("0") => Some(TitleAa::Off),
        Some(_) => None,
    }
}

fn title_aa_policy(value: Option<&str>, respect_dlaa: bool) -> Option<TitleAa> {
    if respect_dlaa && value.is_none_or(|v| v.trim().is_empty()) {
        return Some(TitleAa::Off);
    }
    parse_title_aa(value)
}

fn title_aa_switch() -> TitleAa {
    static SWITCH: OnceLock<TitleAa> = OnceLock::new();
    *SWITCH.get_or_init(|| {
        let value = std::env::var("KELVAROQ_X_TITLE_AA").ok();
        let respect = std::env::var("KELVAROQ_RESPECT_DLAA")
            .ok()
            .is_none_or(|v| v.trim() != "0");
        title_aa_policy(value.as_deref(), respect).unwrap_or_else(|| {
            tracing::warn!(
                "upscaler: KELVAROQ_X_TITLE_AA={} is neither auto, 1 nor 0: auto",
                value.as_deref().unwrap_or_default()
            );
            TitleAa::Auto
        })
    })
}

fn say_title_aa(replaced: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if SAID.swap(true, Relaxed) {
        return;
    }
    if selection(in_force()) == series_s::TAA {
        tracing::info!("upscaler: Series S DLAA replaced by the title's temporal fallback at 1/1");
        return;
    }
    if title_sizes::enabled() {
        tracing::info!(
            upscaler = name(replaced),
            "upscaler: the title's own temporal anti-aliasing selected, sizes follow at frame setup"
        );
        return;
    }
    let mode = if replaced == DLSS { "DLAA" } else { "native AA" };
    tracing::info!(
        upscaler = name(replaced),
        switch = title_aa_switch().word(),
        "upscaler: {mode} asked on a Series X without frame generation: the title's own temporal anti-aliasing, \
         the console's, runs in its place at the output's size (KELVAROQ_X_TITLE_AA=0 gives {mode} back; said once)"
    );
}

fn title_aa_in_force() -> bool {
    title_aa_in_place_of().is_some()
}

fn title_aa_asked_in_place_of() -> Option<u32> {
    let asked = ASKED_UPSCALER.load(Relaxed);
    let (upscaler, _) = answer(
        asked,
        ready(DLSS),
        ready(FSR),
        ready(XESS),
        crate::presentation::framegen::dlssfg::will_generate(),
    );
    title_aa_keeps(upscaler).then_some(upscaler)
}

pub fn title_aa_in_place_of() -> Option<u32> {
    if NOT_USED.get().is_some() {
        return None;
    }
    match selection(in_force()) {
        series_s::TAA => Some(DLSS),
        OWN | title_sizes::TRACKED => title_aa_asked_in_place_of(),
        _ => None,
    }
}

pub fn title_aa_asked_now() -> bool {
    title_aa_asked_in_place_of().is_some()
        || (series_s::enabled() && asked_upscaler() == series_s::TAA)
}

fn title_aa_keeps(upscaler: u32) -> bool {
    upscaler != OWN
        && pick_told(
            crate::device::console::current(),
            6,
            upscaler,
            f32::from_bits(ASKED_SCALE.load(Relaxed)),
            title_own_scale(),
            generating(),
            title_aa_switch(),
        ) == 6
}

const TITLE_AA_WORDS: &str = "The console's temporal anti-aliasing runs in place of the upscaler at the output's size \
                              (Series X, no frame generation).";

fn asked_upscaler() -> u32 {
    answered().0
}

pub(in crate::presentation) fn request() -> (&'static str, f32) {
    let provider = match ASKED_UPSCALER.load(Relaxed) {
        OWN => "off",
        DLSS => "dlss",
        FSR => "fsr",
        XESS => "xess",
        _ => "auto",
    };
    (provider, f32::from_bits(ASKED_SCALE.load(Relaxed)))
}

const TITLE_OWN_SCALE: u32 = 0x3F2A_AAAB;

static TITLE_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(TITLE_OWN_SCALE);

pub fn title_own_scale() -> f32 {
    f32::from_bits(TITLE_SCALE.load(Relaxed))
}

pub fn render_now() -> ([u32; 2], [u32; 2]) {
    let [w, h] = output_size();
    if on() {
        let (rw, rh) = render_size_for(w as i32, h as i32, f32::from_bits(in_force() as u32));
        return ([w, h], [rw.max(1) as u32, rh.max(1) as u32]);
    }
    let scale = title_own_scale();
    ([w, h], [((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1)])
}

pub fn render_by_mode() -> [[u32; 2]; 5] {
    let [w, h] = output_size();
    [1.0f32, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0].map(|scale| {
        let (rw, rh) = render_size_for(w as i32, h as i32, scale);
        [rw.max(1) as u32, rh.max(1) as u32]
    })
}

pub fn set_title_scale(scale: f32) {
    if scale.is_finite() && (0.3..=1.0).contains(&scale) {
        TITLE_SCALE.store(scale.to_bits(), Relaxed);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Most {
    Tiles(i64),
    Size([i32; 2]),
    Off,
}

fn most_tiles() -> i64 {
    i64::from(crate::submission::indirect::most_tiles())
}

fn most_render() -> Most {
    static MOST: OnceLock<Most> = OnceLock::new();
    *MOST.get_or_init(|| {
        let asked = std::env::var("KELVAROQ_RENDER_SIZE_MOST").ok();
        let Some(asked) = asked.as_deref().map(str::trim) else {
            return Most::Tiles(most_tiles());
        };
        if asked.eq_ignore_ascii_case("off") {
            tracing::warn!("upscaler: the render size is not held (KELVAROQ_RENDER_SIZE_MOST=off)");
            return Most::Off;
        }
        let size = asked
            .split_once(['x', 'X'])
            .and_then(|(w, h)| Some([w.trim().parse::<i32>().ok()?, h.trim().parse::<i32>().ok()?]))
            .filter(|s| s.iter().all(|&v| (16..=16384).contains(&v)));
        match size {
            Some(s) => {
                tracing::info!("upscaler: the render size is held at {}x{} (KELVAROQ_RENDER_SIZE_MOST)", s[0], s[1]);
                Most::Size(s)
            }
            None => {
                tracing::warn!("upscaler: KELVAROQ_RENDER_SIZE_MOST={asked} is not a size (<w>x<h>) or off, not used");
                Most::Tiles(most_tiles())
            }
        }
    })
}

fn tiles(w: i32, h: i32) -> i64 {
    i64::from((w + 15) / 16) * i64::from((h + 15) / 16)
}

fn most_of(most: Most, width: i32, height: i32, grid: i32) -> f32 {
    if width <= 0 || height <= 0 {
        return 1.0;
    }
    match most {
        Most::Off => 1.0,
        Most::Size([w, h]) => (w as f32 / width as f32).min(h as f32 / height as f32).min(1.0),
        Most::Tiles(most) => {
            let fits = |s: f32| {
                let (w, h) = sized(width, height, s, grid);
                tiles(w, h) <= most
            };
            if fits(1.0) {
                return 1.0;
            }
            let mut s = ((most * 256) as f64 / (f64::from(width) * f64::from(height)))
                .sqrt()
                .min(1.0) as f32;
            while s > 0.01 && !fits(s) {
                s -= 1.0 / 1024.0;
            }
            s
        }
    }
}

pub fn most_scale_for(width: i32, height: i32) -> f32 {
    most_of(most_render(), width, height, grid())
}

pub fn most_scale() -> f32 {
    let [w, h] = output_size();
    most_scale_for(w as i32, h as i32)
}

fn scale_for(asked: u32, in_place: bool) -> u32 {
    if in_place { TITLE_SCALE.load(Relaxed) } else { asked }
}

pub fn dlaa_held() -> bool {
    f32::from_bits(ASKED_SCALE.load(Relaxed)) > most_scale()
}

fn asked_for() -> u64 {
    let (upscaler, in_place) = answered();
    let scale = scale_for(ASKED_SCALE.load(Relaxed), in_place);
    pack_choice(upscaler, scale)
}

pub fn for_frame_generation() -> bool {
    ASKED_UPSCALER.load(Relaxed) == OWN && upscaler() != OWN
}

pub fn asks_for_frame_generation() -> bool {
    answered().1
}

pub fn own_asked() -> bool {
    ASKED_UPSCALER.load(Relaxed) == OWN
}

pub fn ask_upscaler(which: Option<u32>) {
    let which = if xess_from_environment() { Some(XESS) } else { which };
    let which = which.filter(|w| matches!(*w, OWN | DLSS | FSR | XESS)).unwrap_or(DEFAULT);
    ASKED_UPSCALER.store(which, Relaxed);
}

fn xess_from_environment() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_UPSCALER").is_ok_and(|v| v.trim().eq_ignore_ascii_case("xess")))
}

pub fn not_offered(upscaler: u32) -> Option<&'static str> {
    offered(native_at_start(), unavailable(upscaler))
}

fn offered(native_at_start: bool, unavailable: Option<&'static str>) -> Option<&'static str> {
    if native_at_start { None } else { unavailable }
}

pub fn missing(upscaler: u32, why: &str) {
    if let Some(slot) = upscaler.checked_sub(1).and_then(|i| MISSING.get(i as usize)) {
        let _ = slot.set(why.to_owned());
    }
}

pub fn ask_scale(scale: f64) {
    let custom = scale <= 0.0;
    CUSTOM.store(custom, Relaxed);
    ASKED_SCALE.store(if custom { CUSTOM_SCALE.load(Relaxed) } else { (scale as f32).to_bits() }, Relaxed);
}

pub const CUSTOM_LEAST: f64 = 0.33;

pub fn custom_part(scale: f64) -> f32 {
    scale.clamp(CUSTOM_LEAST, 1.0) as f32
}

pub fn ask_custom(scale: f64) {
    let bits = custom_part(scale).to_bits();
    CUSTOM_SCALE.store(bits, Relaxed);
    if CUSTOM.load(Relaxed) {
        ASKED_SCALE.store(bits, Relaxed);
    }
}

pub fn output_size() -> [u32; 2] {
    last_sizes()
        .map(|(s, _)| [s[2], s[3]])
        .or_else(crate::presentation::display::title_output)
        .unwrap_or([3840, 2160])
}

pub fn reset_hooked(request: usize) {
    RESET_REQUEST.store(request, Relaxed);
}

pub fn render_thread_hooked() {
    RENDER_THREAD.store(true, Relaxed);
}

pub fn not_used(why: &str) {
    let _ = NOT_USED.set(why.to_owned());
}

pub fn live() -> bool {
    NOT_USED.get().is_none() && RESET_REQUEST.load(Relaxed) != 0 && RENDER_THREAD.load(Relaxed)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub answers: Option<(u32, Option<String>)>,
    pub for_frame_generation: bool,
    pub waits: Option<bool>,
    pub held: Option<([i32; 2], f32)>,
}

impl Standing {
    fn english(&self) -> String {
        let mut said = Vec::new();
        if let Some(live) = self.waits {
            said.push(if live { "Waits for the title's frame reset." } else { "Taken at the next start." }.to_owned());
        }
        if let Some((upscaler, version)) = &self.answers {
            said.push(match (*upscaler, self.for_frame_generation) {
                (DLSS, true) => FOR_FRAME_GENERATION_DLSS.to_owned(),
                (_, true) => FOR_FRAME_GENERATION_FSR.to_owned(),
                (DLSS, false) => "DLSS answers.".to_owned(),
                (u, false) => answers_words(name(u), version.as_deref()),
            });
        }
        if let Some(([rw, rh], most)) = self.held {
            said.push(format!(
                "The render size is held at {rw}x{rh} ({:.0} % of the output): larger ones break up in the title's tiled passes.",
                most * 100.0
            ));
        }
        said.join(" ")
    }
}

pub fn model_version() -> Option<String> {
    static VERSION: OnceLock<Option<String>> = OnceLock::new();
    VERSION
        .get_or_init(|| {
            let folder = std::env::var("KELVAROQ_DLSS_PATH").ok().filter(|p| !p.trim().is_empty());
            let path = match folder {
                Some(folder) => format!(r"{}\nvngx_dlss.dll", folder.trim_end_matches('\\')),
                None => std::env::current_exe().ok()?.with_file_name("nvngx_dlss.dll").to_string_lossy().into_owned(),
            };
            crate::diag::overlays::file_version(&path).map(|v| short_version(&v))
        })
        .clone()
}

fn short_version(full: &str) -> String {
    full.strip_suffix(".0").unwrap_or(full).to_owned()
}

pub fn standing() -> Option<Standing> {
    if NOT_USED.get().is_some() {
        return None;
    }
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR | XESS) && !ready(asked) {
        return None;
    }
    if title_aa_in_force() {
        return None;
    }
    let mut st = Standing { answers: None, for_frame_generation: false, waits: None, held: None };
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => st.waits = Some(live()),
        taken => {
            let upscaler = upscaler_of(if taken == NOT_TAKEN { asked_for() } else { taken });
            if matches!(upscaler, DLSS | FSR | XESS) {
                let version = version_of(upscaler);
                st.answers = Some((upscaler, version));
                st.for_frame_generation = asked == OWN;
            }
        }
    }
    if dlaa_held() && asked != OWN {
        let [w, h] = output_size();
        let (rw, rh) = render_size_for(w as i32, h as i32, 1.0);
        st.held = Some(([rw, rh], most_scale()));
    }
    Some(st)
}

pub fn status() -> String {
    if title_aa_in_force() {
        if selection(in_force()) == series_s::TAA {
            return "Series S: the title's temporal fallback replaces DLAA at native size.".to_owned();
        }
        if title_sizes::enabled() {
            return "The console's temporal anti-aliasing runs in place of the upscaler.".to_owned();
        }
        return TITLE_AA_WORDS.to_owned();
    }
    if let Some(st) = standing() {
        return st.english();
    }
    if let Some(why) = NOT_USED.get() {
        let asked = ASKED_UPSCALER.load(Relaxed);
        if native_at_start() && matches!(asked, DLSS | FSR | XESS) {
            return format!("{} at the next start: this run started with the title's own upscaler.", name(asked));
        }
        let lacked = match asked {
            DLSS | FSR | XESS => MISSING[asked as usize - 1].get().map_or(String::new(), |m| format!(" {} not there: {m}.", name(asked))),
            _ => String::new(),
        };
        if SPATIAL.load(Relaxed) {
            return match crate::presentation::upscale::spatial::given_up() {
                Some(failed) => format!("Not there: {why}.{lacked} NVIDIA Image Scaling (Series S fallback) failed: {failed}."),
                None => format!("Not there: {why}.{lacked} NVIDIA Image Scaling upscales the picture (Series S fallback)."),
            };
        }
        return format!("Not there: {why}.{lacked}");
    }
    let mut said = Vec::new();
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR | XESS) && !ready(asked) {
        let why = MISSING[asked as usize - 1].get().map_or("not readied", String::as_str);
        said.push(format!("{} not there: {why}.", name(asked)));
    }
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => {
            said.push(if live() { "Waits for the title's frame reset." } else { "Taken at the next start." }.to_owned());
        }
        taken => match upscaler_of(if taken == NOT_TAKEN { asked_for() } else { taken }) {
            DLSS if asked == OWN => said.push(FOR_FRAME_GENERATION_DLSS.to_owned()),
            FSR if asked == OWN => said.push(FOR_FRAME_GENERATION_FSR.to_owned()),
            DLSS => said.push("DLSS answers.".to_owned()),
            u @ (FSR | XESS) => said.push(answers_words(name(u), version_of(u).as_deref())),
            _ => {}
        },
    }
    if dlaa_held() && asked != OWN {
        said.push(held_words());
    }
    said.join(" ")
}

fn version_of(upscaler: u32) -> Option<String> {
    match upscaler {
        DLSS => model_version(),
        FSR => crate::presentation::upscale::fsr::version(),
        XESS => crate::presentation::upscale::xess::version(),
        _ => None,
    }
}

fn answers_words(name: &str, version: Option<&str>) -> String {
    version.map_or(format!("{name} answers."), |v| format!("{name} {v} answers."))
}

fn held_words() -> String {
    let [w, h] = output_size();
    let (rw, rh) = render_size_for(w as i32, h as i32, 1.0);
    format!(
        "The render size is held at {rw}x{rh} ({:.0} % of the output): larger ones break up in the title's tiled passes.",
        most_scale() * 100.0
    )
}

const FOR_FRAME_GENERATION_DLSS: &str = "Upscaler off with frame generation on: DLSS answers at the title's own render size \
                                         (two thirds of the output, DLSS Quality), whose pass gives frame generation the \
                                         frame's depth and motion vectors.";
const FOR_FRAME_GENERATION_FSR: &str = "Upscaler off with frame generation on: FSR answers at the title's own render size \
                                        (two thirds of the output, FSR Quality), whose pass gives frame generation the \
                                        frame's depth and motion vectors.";

fn taken() -> u64 {
    let asked = asked_for();
    match TAKEN.compare_exchange(NOT_TAKEN, asked, Relaxed, Relaxed) {
        Ok(_) => asked,
        Err(taken) => taken,
    }
}

pub fn render_frame_begins() {
    super::reset::advance(crate::submission::frame::current());
    let request = RESET_REQUEST.load(Relaxed);
    let taken = TAKEN.load(Relaxed);
    if request != 0 && taken != NOT_TAKEN && taken != asked_for() {
        let frame = crate::submission::frame::current();
        let roomed = ROOM_AT.load(Relaxed);
        if roomed == 0 {
            let bytes = crate::textures::mips::drop_kept_all();
            crate::memory::card_budget::pressure::make_room(ROOM_FOR);
            ROOM_AT.store(frame.max(1), Relaxed);
            tracing::info!(
                kept_let_go_mb = bytes >> 20,
                "upscaler: a change waits: the kept mip textures let go and none kept for {} s; the title's reset asked in {ROOM_FRAMES} frames",
                ROOM_FOR.as_secs()
            );
            return;
        }
        if frame < roomed + ROOM_FRAMES {
            return;
        }
        unsafe { (request as *mut u8).write_volatile(1) };
    } else {
        ROOM_AT.store(0, Relaxed);
    }
}

static ROOM_AT: AtomicU64 = AtomicU64::new(0);
const ROOM_FRAMES: u64 = 3;
const ROOM_FOR: std::time::Duration = std::time::Duration::from_secs(8);

pub(crate) fn upscaler() -> u32 {
    upscaler_of(in_force())
}

fn in_force() -> u64 {
    match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    }
}

pub(crate) fn on() -> bool {
    upscaler() != OWN
}

pub fn guard_native_resets() -> bool {
    NOT_USED.get().is_some() && RENDER_THREAD.load(Relaxed) && super::reset::title_aa_guard()
}

pub fn resetting() {
    if guard_native_resets() {
        super::reset::begin(false, true);
        return;
    }
    let asked = asked_for();
    let was = TAKEN.swap(asked, Relaxed);
    super::reset::begin(was != asked, RENDER_THREAD.load(Relaxed));
    crate::submission::slotfree::frame_reset();
    crate::presentation::upscale::rr::forget();
    if was != asked {
        tracing::info!(
            upscaler = name(upscaler_of(asked)),
            scale = f32::from_bits(asked as u32),
            "upscaler: the settings' choice taken at the title's frame reset"
        );
        memory_around_change();
    }
}

const AFTER_CHANGE: std::time::Duration = std::time::Duration::from_secs(5);

fn memory_around_change() {
    fn used_mb() -> Option<u64> {
        crate::host::made().and_then(|h| h.video_memory()).map(|[_, used, ..]| used >> 20)
    }
    fn alive() -> [u64; 4] {
        [
            CREATED.load(Relaxed).saturating_sub(RELEASED.load(Relaxed)),
            crate::presentation::upscale::fsr::contexts_alive(),
            crate::presentation::upscale::xess::contexts_alive(),
            crate::presentation::framegen::dlssfg::features_alive(),
        ]
    }
    let before = used_mb();
    let [dlss, fsr, xess, fg] = alive();
    let (started, finished) = crate::host::submissions();
    let generation = crate::presentation::framegen::dlssfg::lists_in_flight();
    tracing::info!(
        used_mb = ?before,
        dlss_features = dlss,
        fsr_contexts = fsr,
        xess_contexts = xess,
        fg_features = fg,
        submissions_in_flight = started.saturating_sub(finished),
        waiting_for_a_submission = crate::host::retired_waiting(),
        generation_lists_in_flight = ?generation.map(|g| g.0),
        held_for_generation_lists = ?generation.map(|g| g.1),
        "upscaler: card memory at the change (this process's, before the title makes its targets anew)"
    );
    let later = std::thread::Builder::new().name("kelvaroq-upscaler-memory".into()).spawn(move || {
        std::thread::sleep(AFTER_CHANGE);
        let after = used_mb();
        let [dlss, fsr, xess, fg] = alive();
        let change = before.zip(after).map(|(b, a)| a as i64 - b as i64);
        tracing::info!(
            before_mb = ?before,
            after_mb = ?after,
            change_mb = ?change,
            dlss_features = dlss,
            fsr_contexts = fsr,
            xess_contexts = xess,
            fg_features = fg,
            "upscaler: card memory {} s after the change",
            AFTER_CHANGE.as_secs()
        );
    });
    if let Err(e) = later {
        tracing::warn!(error = %e, "upscaler: the card memory after the change is not said");
    }
}

pub fn answers() -> bool {
    upscaler_of(taken()) != OWN
}

fn mode_for(picked: u32, caps: u8, taken: u64) -> u32 {
    match picked {
        7 if selection(taken) == series_s::TAA => 6,
        6 if caps & 0x40 != 0 && upscaler_of(taken) != OWN => 7,
        _ => picked,
    }
}

pub fn answer_mode(picked: u32, caps: u8) -> u32 {
    if (picked == 6 && caps & 0x40 != 0) || (picked == 7 && series_s::enabled()) {
        mode_for(picked, caps, taken())
    } else {
        picked
    }
}

static START_LINE: std::sync::Once = std::sync::Once::new();

fn report_off(reason: impl FnOnce() -> String) {
    START_LINE.call_once(|| {
        let requested = ASKED_UPSCALER.load(Relaxed);
        if let Some(replaced) = title_aa_in_place_of() {
            say_title_aa(replaced);
            println!("dlss           super resolution off: the title's own temporal anti-aliasing");
            return;
        }
        if matches!(requested, DLSS | FSR | XESS) {
            tracing::warn!("graphics: upscaler={} not applied: {}", name(requested), reason());
        }
        println!("dlss           super resolution off");
    });
}

pub fn report_start() {
    road_moire::start();
    quality_lod::enabled();
    crate::overlay::upscaling::report_start();
    tracing::info!(
        "upscaler: KELVAROQ_S_TITLE_AA={}",
        u8::from(series_s::enabled())
    );
    let active = NOT_USED.get().is_none() && on();
    if !active {
        report_off(status);
    } else if for_frame_generation() {
        let by = if upscaler() == FSR {
            "FSR at the title's own render scale"
        } else {
            "DLSS at the title's own render scale"
        };
        println!("dlss           upscaler off with frame generation on: {by} answers the title's upscaler for frame generation's depth and motion vectors");
        tracing::info!("graphics: upscaler=off with frame_generation: {by} answers in place of the title's own upscaler");
    } else if dlaa_held() {
        let most = most_scale() * 100.0;
        println!("dlss           render size held at {most:.0} % of the output");
        tracing::warn!(
            asked = f32::from_bits(ASKED_SCALE.load(Relaxed)),
            "graphics: upscaler_mode not applied as asked: the render size is held at {most:.0} % of the output, past \
             which the title's tiled passes break up"
        );
    }
    crate::presentation::framegen::dlssfg::report_start(active);
}

pub fn render_size(width: i32, height: i32) -> (i32, i32) {
    if width > 0 && height > 0 {
        crate::submission::indirect::note_output([width as u32, height as u32]);
    }
    let taken = taken();
    let (w, h) = sized(width, height, held(f32::from_bits(taken as u32), width, height, upscaler_of(taken)), grid());
    if width > 0 && height > 0 && on() {
        START_LINE.call_once(|| {
            let mode = mode_word(perf_quality(w as f32 / width as f32));
            let backend = match upscaler() {
                FSR => "fsr",
                XESS => "xess",
                _ => "dlss",
            };
            println!("{backend:<15}super resolution on ({mode}), render {w}x{h}, output {width}x{height}");
        });
    }
    (w, h)
}

fn sized(width: i32, height: i32, scale: f32, grid: i32) -> (i32, i32) {
    let side = |output: i32| {
        if grid <= 1 {
            return ((scale * output as f32) as i32).clamp(1, output.max(1));
        }
        let lines = (f64::from(output) * f64::from(scale) / f64::from(grid) + 0.5).floor() as i32;
        lines.min(output / grid).max(1) * grid
    };
    (side(width), side(height))
}

pub fn render_size_asked(width: i32, height: i32) -> (i32, i32) {
    let packed = match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    };
    sized(width, height, held(f32::from_bits(packed as u32), width, height, upscaler_of(packed)), grid())
}

pub fn render_size_for(width: i32, height: i32, scale: f32) -> (i32, i32) {
    sized(width, height, held(scale, width, height, upscaler()), grid())
}

fn held(scale: f32, width: i32, height: i32, upscaler: u32) -> f32 {
    let least = if upscaler == XESS { crate::presentation::upscale::xess::LEAST_SCALE } else { 0.0 };
    scale.min(most_scale_for(width, height)).max(least)
}

const FFX_OK: u32 = 0;
const FFX_ERROR: u32 = 1;
const FFX_UNKNOWN_DESCTYPE: u32 = 2;
const FFX_PARAMETER: u32 = 6;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const QUERY_PHASE_COUNT: u64 = 0x0001_0004;
const QUERY_JITTER_OFFSET: u64 = 0x0001_0005;
const QUERY_GPU_MEMORY: u64 = 0x0001_0008;
pub(super) const FFX_HDR: u32 = 1 << 0;
pub(super) const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
pub(super) const FFX_MV_JITTERED: u32 = 1 << 2;
pub(super) const FFX_DEPTH_INVERTED: u32 = 1 << 3;
pub(super) const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

const NGX_VERSION_API: u32 = 0x15;
const NGX_ENGINE_CUSTOM: i32 = 0;
const NGX_FEATURE_SUPER_SAMPLING: i32 = 1;
const DLSS_IS_HDR: i32 = 1 << 0;
const DLSS_MV_LOW_RES: i32 = 1 << 1;
const DLSS_MV_JITTERED: i32 = 1 << 2;
const DLSS_DEPTH_INVERTED: i32 = 1 << 3;
const DLSS_AUTO_EXPOSURE: i32 = 1 << 6;
const PRESET_K: u32 = 11;
const PRESET_M: u32 = 13;
pub const PRESET_RECOMMENDED: u32 = u32::MAX;

pub(crate) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

type InitProjectId = unsafe extern "C" fn(
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
    data_path: *const u16,
    device: *mut c_void,
    version: u32,
    info: *const CommonInfo,
) -> u32;
pub(crate) type GetParams = unsafe extern "C" fn(out: *mut *mut Params) -> u32;
pub(crate) type DestroyParams = unsafe extern "C" fn(params: *mut Params) -> u32;
pub(crate) type CreateFeature =
    unsafe extern "C" fn(list: *mut c_void, feature: i32, params: *mut Params, handle: *mut *mut c_void) -> u32;
pub(crate) type EvaluateFeature =
    unsafe extern "C" fn(list: *mut c_void, handle: *const c_void, params: *const Params, progress: *const c_void) -> u32;
pub(crate) type ReleaseFeature = unsafe extern "C" fn(handle: *mut c_void) -> u32;
type LogCallback = unsafe extern "C" fn(message: *const u8, level: u32, feature: i32);

#[repr(C)]
struct CommonInfo {
    paths: *const *const u16,
    path_count: u32,
    internal: *mut c_void,
    log: Option<LogCallback>,
    log_level: u32,
    other_sinks_off: bool,
}

#[repr(C)]
pub(crate) struct Params {
    vtable: *const usize,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    set_u32: usize,
    set_i32: usize,
    set_f32: usize,
    set_d3d12: usize,
    set_pointer: usize,
    get_u32: usize,
    get_i32: usize,
    get_f32: usize,
    name: &'static str,
}

const LAYOUTS: [Layout; 2] = [
    Layout {
        set_u32: 4,
        set_i32: 3,
        set_f32: 6,
        set_d3d12: 1,
        set_pointer: 0,
        get_u32: 12,
        get_i32: 11,
        get_f32: 14,
        name: "overloads in reverse order",
    },
    Layout {
        set_u32: 3,
        set_i32: 4,
        set_f32: 1,
        set_d3d12: 6,
        set_pointer: 7,
        get_u32: 11,
        get_i32: 12,
        get_f32: 9,
        name: "overloads in declared order",
    },
];

#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub(crate) params: *mut Params,
    pub(crate) layout: Layout,
}

impl Map {
    fn slot(&self, index: usize) -> usize {
        unsafe { (*self.params).vtable.add(index).read() }
    }

    pub(crate) fn set_u32(&self, name: &std::ffi::CStr, value: u32) {
        let f: unsafe extern "C" fn(*mut Params, *const u8, u32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_u32)) };
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_i32(&self, name: &std::ffi::CStr, value: i32) {
        let f: unsafe extern "C" fn(*mut Params, *const u8, i32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_i32)) };
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_f32(&self, name: &std::ffi::CStr, value: f32) {
        let f: unsafe extern "C" fn(*mut Params, *const u8, f32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_f32)) };
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_resource(&self, name: &std::ffi::CStr, value: *mut c_void) {
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_d3d12)) };
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_pointer(&self, name: &std::ffi::CStr, value: *const c_void) {
        let f: unsafe extern "C" fn(*mut Params, *const u8, *const c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_pointer)) };
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    fn get(&self, index: usize, name: &std::ffi::CStr) -> Option<u64> {
        let mut out = 0u64;
        let f: unsafe extern "C" fn(*const Params, *const u8, *mut u64) -> u32 =
            unsafe { std::mem::transmute(self.slot(index)) };
        let result = unsafe { f(self.params, name.as_ptr().cast(), &mut out) };
        succeeded(result).then_some(out)
    }

    pub(crate) fn get_i32(&self, name: &std::ffi::CStr) -> Option<i32> {
        self.get(self.layout.get_i32, name).map(|v| v as u32 as i32)
    }

    pub(crate) fn get_u32(&self, name: &std::ffi::CStr) -> Option<u32> {
        self.get(self.layout.get_u32, name).map(|v| v as u32)
    }
}

pub(crate) struct Ngx {
    pub(crate) capability: GetParams,
    pub(crate) allocate: GetParams,
    pub(crate) destroy: DestroyParams,
    pub(crate) create: CreateFeature,
    pub(crate) evaluate: EvaluateFeature,
    pub(crate) release: ReleaseFeature,
    pub(crate) layout: Layout,
    preset: u32,
    negate_jitter: bool,
}

unsafe impl Send for Ngx {}
unsafe impl Sync for Ngx {}

static NGX: OnceLock<Ngx> = OnceLock::new();

pub(crate) fn ngx() -> Option<&'static Ngx> {
    NGX.get()
}

static LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn core_folders() -> Vec<String> {
    [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ]
    .into_iter()
    .filter_map(|(key, value)| registry_text(key, value))
    .collect()
}

fn registry_text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = wide(key);
    let value = wide(value);
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn load_core() -> Result<(usize, String), String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let mut tried = Vec::new();
    let named = core_folders().into_iter().map(|folder| format!(r"{}\_nvngx.dll", folder.trim_end_matches('\\')));
    for path in named.chain(["_nvngx.dll".to_owned(), "nvngx.dll".to_owned()]) {
        let w = wide(&path);
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok((module as usize, path));
        }
        tried.push(path);
    }
    Err(format!("no NGX core ({})", tried.join(", ")))
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the NGX core has no {}", name.to_string_lossy())),
    }
}

unsafe extern "C" fn ngx_log(message: *const u8, _level: u32, _feature: i32) {
    if message.is_null() {
        return;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    tracing::debug!("NGX: the library says: {}", text.to_string_lossy().trim_end());
}

fn probe(allocate: GetParams, destroy: DestroyParams) -> Option<Layout> {
    for layout in LAYOUTS {
        let mut params = std::ptr::null_mut();
        if !succeeded(unsafe { allocate(&mut params) }) || params.is_null() {
            return None;
        }
        let map = Map { params, layout };
        map.set_u32(c"kelvaroq.probe.u32", 0x1234_5678);
        map.set_f32(c"kelvaroq.probe.f32", 2.5);
        let whole = map.get_u32(c"kelvaroq.probe.u32") == Some(0x1234_5678)
            && map.get(layout.get_f32, c"kelvaroq.probe.f32").map(|v| v as u32) == Some(2.5f32.to_bits());
        unsafe { destroy(params) };
        if whole {
            return Some(layout);
        }
    }
    None
}

static LAUNCHER_PRESET: OnceLock<u32> = OnceLock::new();

pub fn configure_launcher(preset: Option<u32>) {
    if preset.is_some() && std::env::var_os("KELVAROQ_DLSS_PRESET").is_some() {
        tracing::warn!("graphics: dlss_preset not applied: overridden by KELVAROQ_DLSS_PRESET");
    }
    let _ = LAUNCHER_PRESET.set(preset.unwrap_or(0));
}

pub fn launcher_backend_missing() -> bool {
    LAUNCHER_PRESET.get().is_some() && matches!(ASKED_UPSCALER.load(Relaxed), DLSS | FSR | XESS) && asked_upscaler() == OWN
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Environment,
    Launcher,
    Card(Tier),
    Table,
    Engine,
}

impl Why {
    fn said(self) -> String {
        match self {
            Why::Environment => "set by KELVAROQ_DLSS_PRESET".to_owned(),
            Why::Launcher => "the launcher's choice".to_owned(),
            Why::Card(tier) => format!(
                "the default on this card ({}): K in every mode, as M costs an RTX 20 or 30 (no FP8) \
                 about a fifth of its frames",
                tier.word()
            ),
            Why::Table => {
                "the launcher's default: NVIDIA's table for the mode (K in DLAA, Quality and Balanced, M in Performance, \
                 L in Ultra Performance)"
                    .to_owned()
            }
            Why::Engine => "no launcher file: the engine's own".to_owned(),
        }
    }
}

fn choose(environment: Option<&str>, launcher: Option<u32>, card: impl FnOnce() -> Tier) -> (u32, Why) {
    if let Some(v) = environment {
        let v = v.trim();
        let preset = match v.parse::<u32>() {
            Ok(n) => n,
            Err(_) => match v.to_ascii_uppercase().as_bytes() {
                [c @ b'A'..=b'O'] => u32::from(c - b'A') + 1,
                _ => PRESET_M,
            },
        };
        return (preset, Why::Environment);
    }
    if launcher == Some(PRESET_RECOMMENDED) {
        return (0, Why::Table);
    }
    if let Some(n) = launcher.filter(|&n| n != 0) {
        return (n, Why::Launcher);
    }
    match card() {
        tier @ (Tier::Rtx20 | Tier::Rtx30) => (PRESET_K, Why::Card(tier)),
        _ if launcher.is_some() => (0, Why::Table),
        _ => (PRESET_M, Why::Engine),
    }
}

fn card() -> Tier {
    if crate::host::made().is_some() { offer::tier() } else { Tier::Unknown }
}

fn chosen() -> (u32, Why) {
    choose(std::env::var("KELVAROQ_DLSS_PRESET").ok().as_deref(), LAUNCHER_PRESET.get().copied(), card)
}

pub fn expected_default_preset() -> Option<char> {
    let (preset, why) = chosen();
    expected(preset, why, chosen_mode())
}

fn expected(preset: u32, why: Why, mode: usize) -> Option<char> {
    match why {
        Why::Card(_) => Some('K'),
        _ if preset == 0 => expected_for_mode(mode),
        _ => None,
    }
}

fn expected_for_mode(mode: usize) -> Option<char> {
    match mode {
        0..=2 => Some('K'),
        3 => Some('M'),
        4 => Some('L'),
        _ => None,
    }
}

fn preset_name(preset: u32) -> String {
    match preset {
        1..=15 => char::from(b'A' + (preset - 1) as u8).to_string(),
        n => n.to_string(),
    }
}

pub(crate) const PROJECT_ID: &std::ffi::CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";

pub fn prepare() -> Result<String, String> {
    let _zone = kelvaroq_tracy::zone!("upscaler: prepare");
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let (module, core) = load_core()?;
    let init = export(module, c"NVSDK_NGX_D3D12_Init_ProjectID")?;
    let get_capability = export(module, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?;
    let allocate = export(module, c"NVSDK_NGX_D3D12_AllocateParameters")?;
    let destroy = export(module, c"NVSDK_NGX_D3D12_DestroyParameters")?;
    let create = export(module, c"NVSDK_NGX_D3D12_CreateFeature")?;
    let evaluate = export(module, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
    let release = export(module, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
    let (init, get_capability, allocate, destroy, create, evaluate, release): (
        InitProjectId,
        GetParams,
        GetParams,
        DestroyParams,
        CreateFeature,
        EvaluateFeature,
        ReleaseFeature,
    ) = unsafe {
        (
            std::mem::transmute::<usize, InitProjectId>(init),
            std::mem::transmute::<usize, GetParams>(get_capability),
            std::mem::transmute::<usize, GetParams>(allocate),
            std::mem::transmute::<usize, DestroyParams>(destroy),
            std::mem::transmute::<usize, CreateFeature>(create),
            std::mem::transmute::<usize, EvaluateFeature>(evaluate),
            std::mem::transmute::<usize, ReleaseFeature>(release),
        )
    };
    let model = std::env::var("KELVAROQ_DLSS_PATH").ok().filter(|p| !p.trim().is_empty());
    let paths: &'static [*const u16] = Box::leak(
        model.as_deref().map(|p| Box::leak(wide(p).into_boxed_slice()).as_ptr()).into_iter().collect(),
    );
    let log = std::env::var_os("KELVAROQ_DLSS_LOG").is_some_and(|v| v == "1");
    let info: &'static CommonInfo = Box::leak(Box::new(CommonInfo {
        paths: if paths.is_empty() { std::ptr::null() } else { paths.as_ptr() },
        path_count: paths.len() as u32,
        internal: std::ptr::null_mut(),
        log: log.then_some(ngx_log as LogCallback),
        log_level: u32::from(log),
        other_sinks_off: false,
    }));
    let data = wide(&std::env::temp_dir().to_string_lossy());
    let result = crate::diag::start_memory::watch(
        crate::diag::start_memory::Made::Own,
        || "NGX's start (DLSS and its frame generation)".to_owned(),
        || unsafe {
            init(
                PROJECT_ID.as_ptr().cast(),
                NGX_ENGINE_CUSTOM,
                c"1.0".as_ptr().cast(),
                data.as_ptr(),
                host.device.as_raw(),
                NGX_VERSION_API,
                info,
            )
        },
    );
    if !succeeded(result) {
        return Err(format!("NGX init refused ({result:#x}; core {core})"));
    }
    let layout = probe(allocate, destroy).ok_or("NGX's parameter maps have neither known layout")?;
    let mut caps = std::ptr::null_mut();
    let result = unsafe { get_capability(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout };
    let available = map.get_i32(c"SuperSampling.Available");
    let old_driver = map.get_i32(c"SuperSampling.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"SuperSampling.FeatureInitResult");
    let rr_probe = crate::presentation::upscale::rr::Probe {
        available: map.get_i32(c"SuperSamplingDenoising.Available"),
        needs_driver: map.get_i32(c"SuperSamplingDenoising.NeedsUpdatedDriver"),
        min_driver: [
            map.get_i32(c"SuperSamplingDenoising.MinDriverVersionMajor"),
            map.get_i32(c"SuperSamplingDenoising.MinDriverVersionMinor"),
        ],
        init_result: map.get_i32(c"SuperSamplingDenoising.FeatureInitResult"),
        model: crate::presentation::upscale::rr::model_there(),
    };
    unsafe { destroy(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err("DLSS needs a newer driver".to_owned());
    }
    if available != Some(1) {
        return Err(format!(
            "DLSS is not available (SuperSampling.Available {available:?}, FeatureInitResult {init_result:?}; \
             model folder {})",
            model.as_deref().unwrap_or("none: KELVAROQ_DLSS_PATH unset")
        ));
    }
    let (preset, why) = chosen();
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(preset = %preset_name(preset), why = %why.said(), "DLSS: the preset asked for every mode");
    }
    let negate_jitter = std::env::var("KELVAROQ_DLSS_JITTER").as_deref() == Ok("negate");
    tracing::info!("{}", crate::presentation::upscale::rr::probed(&rr_probe));
    let _ = NGX.set(Ngx {
        capability: get_capability,
        allocate,
        destroy,
        create,
        evaluate,
        release,
        layout,
        preset,
        negate_jitter,
    });
    Ok(format!(
        "NGX core {core}, model folder {}, preset {}, parameter maps with {}{}",
        model.as_deref().unwrap_or("none (the program's own)"),
        preset_name(preset),
        layout.name,
        if negate_jitter { ", jitter negated (KELVAROQ_DLSS_JITTER=negate)" } else { "" }
    ))
}

const PROBE_RENDER: [u32; 2] = [960, 540];
const PROBE_OUTPUT: [u32; 2] = [1920, 1080];

const PROBE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub fn probe_feature() -> Result<String, String> {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_FENCE_FLAG_NONE, ID3D12CommandAllocator, ID3D12Fence, ID3D12GraphicsCommandList,
    };
    let _zone = kelvaroq_tracy::zone!("upscaler: probe DLSS");
    let ngx = ngx().ok_or("NGX is not ready")?;
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let began = std::time::Instant::now();
    let _held = lock();
    unsafe {
        let allocator: ID3D12CommandAllocator =
            host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| format!("no allocator ({e})"))?;
        let list: ID3D12GraphicsCommandList = host
            .device
            .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)
            .map_err(|e| format!("no list ({e})"))?;
        let fence: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| format!("no fence ({e})"))?;
        let mut params = std::ptr::null_mut();
        let result = (ngx.allocate)(&mut params);
        if !succeeded(result) || params.is_null() {
            let _ = list.Close();
            return Err(format!("NGX gave no parameter map ({result:#x})"));
        }
        let map = Map { params, layout: ngx.layout };
        map.set_u32(c"CreationNodeMask", 1);
        map.set_u32(c"VisibilityNodeMask", 1);
        map.set_u32(c"Width", PROBE_RENDER[0]);
        map.set_u32(c"Height", PROBE_RENDER[1]);
        map.set_u32(c"OutWidth", PROBE_OUTPUT[0]);
        map.set_u32(c"OutHeight", PROBE_OUTPUT[1]);
        map.set_i32(c"PerfQualityValue", perf_quality(PROBE_RENDER[0] as f32 / PROBE_OUTPUT[0] as f32));
        map.set_i32(c"DLSS.Feature.Create.Flags", DLSS_MV_LOW_RES);
        map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
        map.set_i32(c"FreeMemOnReleaseFeature", 1);
        let mut handle = std::ptr::null_mut();
        let made = (ngx.create)(list.as_raw(), NGX_FEATURE_SUPER_SAMPLING, params, &mut handle);
        let closed = list.Close();
        let ran = closed.and_then(|()| host.run_own(&list, &fence, 1));
        let finished = ran.is_ok() && {
            while fence.GetCompletedValue() < 1 && began.elapsed() < PROBE_WAIT {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            fence.GetCompletedValue() >= 1
        };
        if !finished {
            std::mem::forget((allocator, list, fence));
            return Err(format!("its list did not finish on the card in {PROBE_WAIT:?} (made: {made:#x})"));
        }
        if succeeded(made) && !handle.is_null() {
            (ngx.release)(handle);
        }
        (ngx.destroy)(params);
        if let Err(e) = ran {
            return Err(format!("its list did not run ({e})"));
        }
        if !succeeded(made) || handle.is_null() {
            return Err(format!("NGX did not make the feature ({made:#x})"));
        }
    }
    Ok(format!(
        "a feature of {}x{} to {}x{} made, run and let go in {:.0} ms",
        PROBE_RENDER[0],
        PROBE_RENDER[1],
        PROBE_OUTPUT[0],
        PROBE_OUTPUT[1],
        began.elapsed().as_secs_f64() * 1e3
    ))
}

#[derive(Default)]
pub(crate) struct TitleAaPick(AtomicBool);

impl TitleAaPick {
    pub(crate) fn record(
        &self,
        answered: u32,
        replacement: impl FnOnce() -> Option<u32>,
    ) -> Option<u32> {
        let replaced = if answered == 6 { replacement() } else { None };
        self.0.store(replaced.is_some(), Relaxed);
        replaced
    }

    pub(crate) fn active(&self) -> bool {
        self.0.load(Relaxed)
    }
}

pub(crate) static TITLE_AA_PICK: TitleAaPick = TitleAaPick(AtomicBool::new(false));

pub fn mode_picked(picked: u32, answered: u32) {
    if answered != 7 {
        report_off(|| format!("the title selected mode {answered}"));
    }
    if let Some(replaced) = TITLE_AA_PICK.record(answered, title_aa_in_place_of) {
        say_title_aa(replaced);
        if replaced == DLSS {
            road_moire::title_aa();
        }
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    if picked != answered && !SAID.swap(true, Relaxed) {
        if answered == 6 {
            tracing::info!(picked, answered, "upscaler: Series S temporal fallback selected");
        } else {
            tracing::debug!(picked, answered, "upscaler: the title's mode pick changed");
        }
    }
    FORCED.fetch_add(u64::from(picked != answered), Relaxed);
}

struct Feature {
    handle: usize,
    params: usize,
    kind: Kind,
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    history: history::History,
    lighting: lighting::Filter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Super,
    Reconstruction,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Super => "Super Resolution",
            Kind::Reconstruction => "Ray Reconstruction",
        }
    }
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let _held = lock();
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = format_args!("{result:#x}"), "DLSS: a feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
        RELEASED.fetch_add(1, Relaxed);
    }
}

struct Context {
    recovery: super::recovery::Recovery,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    feature: Mutex<Option<Arc<Feature>>>,
    spare: Mutex<Option<Arc<Feature>>>,
    refused: Mutex<Option<([u32; 2], [u32; 2], bool, Kind)>>,
    fsr: Option<crate::presentation::upscale::fsr::Context>,
    xess: Option<crate::presentation::upscale::xess::Context>,
    spatial: bool,
}

impl Context {
    fn answered_by(&self) -> &'static str {
        match (self.spatial, &self.fsr, &self.xess) {
            (true, ..) => "NIS",
            (_, Some(_), _) => "FSR",
            (_, _, Some(_)) => "XeSS",
            _ => "DLSS",
        }
    }
}

static CREATED: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
static FORCED: AtomicU64 = AtomicU64::new(0);
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static NO_EXPOSURE: AtomicU64 = AtomicU64::new(0);
static QUERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static SIZES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static RENDER_WIDTHS: [AtomicU32; 2] = [AtomicU32::new(u32::MAX), AtomicU32::new(0)];

pub(crate) fn evaluated() -> u64 {
    EVALUATED.load(Relaxed)
}

pub(crate) fn chosen_mode() -> usize {
    if chosen_custom().is_some() {
        return 5;
    }
    match perf_quality(f32::from_bits(in_force() as u32)) {
        5 => 0,
        2 => 1,
        1 => 2,
        0 => 3,
        _ => 4,
    }
}

pub(crate) fn chosen_custom() -> Option<u32> {
    CUSTOM.load(Relaxed).then(|| (f32::from_bits(in_force() as u32) * 100.0).round() as u32)
}

pub(crate) fn last_sizes() -> Option<([u32; 4], bool)> {
    let sizes = SIZES.each_ref().map(|v| v.load(Relaxed));
    let [least, most] = RENDER_WIDTHS.each_ref().map(|v| v.load(Relaxed));
    (sizes[0] > 0 && sizes[2] > 0).then_some((sizes, least < most))
}
static REACTIVE_GIVEN: AtomicU64 = AtomicU64::new(0);

const JITTER_WINDOW: u32 = 600;

const RESET_RUNS_SAID: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
struct JitterSpan {
    range: [f32; 4],
    dispatches: u32,
    still: u32,
    resets: u32,
    reset_runs: u32,
    longest_run: u32,
    run: u32,
}

impl JitterSpan {
    const fn new() -> Self {
        Self {
            range: [f32::MAX, f32::MIN, f32::MAX, f32::MIN],
            dispatches: 0,
            still: 0,
            resets: 0,
            reset_runs: 0,
            longest_run: 0,
            run: 0,
        }
    }

    fn add(&mut self, jitter: [f32; 2], reset: bool) -> (Option<u32>, Option<JitterSpan>) {
        let r = &mut self.range;
        *r = [r[0].min(jitter[0]), r[1].max(jitter[0]), r[2].min(jitter[1]), r[3].max(jitter[1])];
        self.dispatches += 1;
        self.still += u32::from(jitter == [0.0, 0.0]);
        let mut ended = None;
        if reset {
            self.resets += 1;
            self.reset_runs += u32::from(self.run == 0);
            self.run += 1;
            self.longest_run = self.longest_run.max(self.run);
        } else if self.run > 0 {
            ended = Some(self.run);
            self.run = 0;
        }
        if self.dispatches < JITTER_WINDOW {
            return (ended, None);
        }
        let full = *self;
        *self = Self { run: self.run, ..Self::new() };
        (ended, Some(full))
    }
}

fn jitter_line(jitter: [f32; 2], reset: bool) {
    static SPAN: Mutex<JitterSpan> = Mutex::new(JitterSpan::new());
    static RUNS_SAID: AtomicU32 = AtomicU32::new(0);
    let (ended, full) = SPAN.lock().unwrap_or_else(|e| e.into_inner()).add(jitter, reset);
    if let Some(run) = ended
        && RUNS_SAID.fetch_add(1, Relaxed) < RESET_RUNS_SAID
    {
        tracing::info!(
            frame = crate::submission::frame::current(),
            dispatches = run,
            "upscaler: a run of history resets the title asked has ended (dispatches: those in the run, in a row; \
             frame: the one whose dispatch asked none again; the first {RESET_RUNS_SAID} runs are said, the others \
             are counted in the jitter line)"
        );
    }
    if let Some(s) = full {
        tracing::info!(
            x = format_args!("{:.3}..{:.3}", s.range[0], s.range[1]),
            y = format_args!("{:.3}..{:.3}", s.range[2], s.range[3]),
            none = s.still,
            dispatches = s.dispatches,
            resets = s.resets,
            reset_runs = s.reset_runs,
            longest_reset_run = s.longest_run,
            frame = crate::submission::frame::current(),
            reactive_masks = REACTIVE_GIVEN.swap(0, Relaxed),
            "upscaler: the jitter the title passed over its last dispatches (none: those that passed 0 0; resets: \
             those that asked a history reset, in reset_runs runs in a row begun here; reactive masks: those whose \
             reactive mask went to DLSS)"
        );
    }
}

static JITTER: Mutex<Option<[f32; 4]>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
static PRE_EXPOSURE: Mutex<Option<([f32; 2], u64)>> = Mutex::new(None);

#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    resources: [usize; 5],
    sizes: [u32; 4],
    reset: bool,
    sound: [bool; 2],
}

#[cfg(feature = "diagnostics")]
fn asked(now: Asked, pre_exposure: f32, frame_ms: f32) {
    static LAST: Mutex<Option<Asked>> = Mutex::new(None);
    static SAID: AtomicU64 = AtomicU64::new(0);
    {
        let mut p = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner());
        let p = p.get_or_insert(([f32::MAX, f32::MIN], 0));
        if pre_exposure.is_finite() {
            p.0 = [p.0[0].min(pre_exposure), p.0[1].max(pre_exposure)];
        } else {
            p.1 += 1;
        }
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(now) {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    drop(last);
    if first || SAID.fetch_add(1, Relaxed) >= 200 {
        return;
    }
    let [colour, depth, vectors, exposure, output] = now.resources;
    tracing::debug!(
        frame = crate::submission::frame::current(),
        colour = format_args!("{colour:#x}"),
        depth = format_args!("{depth:#x}"),
        motion_vectors = format_args!("{vectors:#x}"),
        exposure = format_args!("{exposure:#x}"),
        output = format_args!("{output:#x}"),
        render = format_args!("{}x{}", now.sizes[0], now.sizes[1]),
        upscale = format_args!("{}x{}", now.sizes[2], now.sizes[3]),
        reset = now.reset,
        pre_exposure,
        frame_ms,
        "upscaler: a dispatch asks other than the one before it"
    );
}

fn header_type(desc: *const u8) -> u64 {
    unsafe { desc.cast::<u64>().read_unaligned() }
}

fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

pub extern "system" fn create_context(context: *mut *mut c_void, desc: *const u8, _alloc: *const c_void) -> u32 {
    let _zone = kelvaroq_tracy::zone!("upscaler: create context");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != CREATE_UPSCALE {
        once_unknown("create", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let upscaler = match upscaler_of(taken()) {
        _ if SPATIAL.load(Relaxed) => NIS,
        OWN => [DLSS, FSR, XESS].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
        u => u,
    };
    let (fsr, code) = match upscaler {
        FSR => {
            let (fsr, code) = crate::presentation::upscale::fsr::create(desc);
            (Some(fsr), code)
        }
        _ => (None, FFX_OK),
    };
    let xess = (upscaler == XESS).then(crate::presentation::upscale::xess::Context::new);
    let ctx = Context {
        recovery: super::recovery::Recovery::default(),
        flags: read(desc, 0x10),
        max_render: [read(desc, 0x14), read(desc, 0x18)],
        max_upscale: [read(desc, 0x1C), read(desc, 0x20)],
        feature: Mutex::new(None),
        spare: Mutex::new(None),
        refused: Mutex::new(None),
        fsr,
        xess,
        spatial: upscaler == NIS,
    };
    tracing::info!(
        upscaler = name(upscaler),
        flags = format_args!("{:#x}", ctx.flags),
        hdr = ctx.flags & FFX_HDR != 0,
        depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0,
        auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0,
        max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
        max_upscale = format_args!("{}x{}", ctx.max_upscale[0], ctx.max_upscale[1]),
        "upscaler: the title made its FidelityFX context"
    );
    RENDER_WIDTHS[0].store(u32::MAX, Relaxed);
    RENDER_WIDTHS[1].store(0, Relaxed);
    if !ctx.spatial {
        CONTEXT_RENDER.store((u64::from(ctx.max_render[0]) << 32) | u64::from(ctx.max_render[1]), Relaxed);
    }
    unsafe { context.write(Box::into_raw(Box::new(ctx)).cast()) };
    code
}

static CONTEXT_RENDER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn context_render() -> Option<[u32; 2]> {
    let v = CONTEXT_RENDER.load(Relaxed);
    (v != 0).then_some([(v >> 32) as u32, v as u32])
}

pub extern "system" fn destroy_context(context: *mut *mut c_void, _alloc: *const c_void) -> u32 {
    if context.is_null() {
        return FFX_PARAMETER;
    }
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    drop(unsafe { Box::from_raw(ctx.cast::<Context>()) });
    crate::presentation::upscale::rr::forget();
    unsafe { context.write(std::ptr::null_mut()) };
    tracing::debug!("upscaler: the title destroyed its FidelityFX context");
    FFX_OK
}

fn halton(index: i32, base: i32) -> f32 {
    let (mut f, mut result) = (1.0f32, 0.0f32);
    let mut current = index;
    while current > 0 {
        f /= base as f32;
        result += f * (current % base) as f32;
        current = (current as f32 / base as f32).floor() as i32;
    }
    result
}

pub extern "system" fn query(context: *mut *mut c_void, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return FFX_PARAMETER;
    }
    let ctx = if context.is_null() { std::ptr::null_mut() } else { unsafe { context.read() } };
    let mut spatial = ctx.is_null() && SPATIAL.load(Relaxed);
    if !ctx.is_null() {
        let ctx = unsafe { &*ctx.cast::<Context>() };
        spatial = ctx.spatial;
        if let Some(fsr) = &ctx.fsr
            && let Some(code) = crate::presentation::upscale::fsr::query(fsr, desc)
        {
            let i = match header_type(desc) {
                QUERY_PHASE_COUNT => 0,
                QUERY_JITTER_OFFSET => 1,
                _ => 2,
            };
            QUERIES[i].fetch_add(1, Relaxed);
            return code;
        }
    }
    let desc = desc.cast_const();
    match header_type(desc) {
        QUERY_PHASE_COUNT => {
            QUERIES[0].fetch_add(1, Relaxed);
            let render: u32 = read(desc, 0x10);
            let display: u32 = read(desc, 0x14);
            let out: *mut i32 = read(desc, 0x18);
            if render == 0 || out.is_null() {
                return FFX_PARAMETER;
            }
            let count = inputs::phases(render, display, spatial);
            unsafe { out.write(count) };
            FFX_OK
        }
        QUERY_JITTER_OFFSET => {
            QUERIES[1].fetch_add(1, Relaxed);
            let index: i32 = read(desc, 0x10);
            let count: i32 = read(desc, 0x14);
            let (x, y): (*mut f32, *mut f32) = (read(desc, 0x18), read(desc, 0x20));
            if count <= 0 || x.is_null() || y.is_null() {
                return FFX_PARAMETER;
            }
            let offset = inputs::offset(index, count, spatial);
            unsafe {
                x.write(offset[0]);
                y.write(offset[1]);
            }
            FFX_OK
        }
        QUERY_GPU_MEMORY => {
            QUERIES[2].fetch_add(1, Relaxed);
            let out: *mut u64 = read(desc, 0x10);
            if out.is_null() {
                return FFX_PARAMETER;
            }
            unsafe {
                out.write_unaligned(0);
                out.add(1).write_unaligned(0);
            }
            FFX_OK
        }
        other => {
            QUERIES[3].fetch_add(1, Relaxed);
            once_unknown("query", other);
            FFX_UNKNOWN_DESCTYPE
        }
    }
}

fn once_unknown(call: &str, kind: u64) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(call, kind = format_args!("{kind:#x}"), "DLSS: a FidelityFX description of a kind not answered (said once)");
    }
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = format_args!("{result:#x}"),
            "DLSS: a call failed (said once; counted)"
        );
    }
}

fn perf_quality(ratio: f32) -> i32 {
    match ratio {
        r if r >= 0.999 => 5,
        r if r >= 0.65 => 2,
        r if r >= 0.57 => 1,
        r if r >= 0.49 => 0,
        _ => 3,
    }
}

fn feature_quality(render: [u32; 2], output: [u32; 2]) -> i32 {
    perf_quality(render[0] as f32 / output[0].max(1) as f32)
}

pub fn applied() -> (&'static str, &'static str, Option<[u32; 2]>) {
    let word = match upscaler() {
        DLSS => "dlss",
        FSR => "fsr",
        XESS => "xess",
        NIS => "nis",
        _ => "off",
    };
    let sizes = last_sizes().map(|(s, _)| s);
    let mode = match sizes {
        Some([rw, _, ow, _]) if ow > 0 => mode_word(perf_quality(rw as f32 / ow as f32)),
        _ => mode_word(perf_quality(f32::from_bits(in_force() as u32))),
    };
    (word, mode, sizes.map(|[rw, rh, _, _]| [rw, rh]))
}

static MADE_RENDER: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub fn made_render() -> Option<[u32; 2]> {
    let made = MADE_RENDER.each_ref().map(|v| v.load(Relaxed));
    (made[0] > 0 && made[1] > 0).then_some(made)
}

pub fn custom_percent() -> Option<u32> {
    CUSTOM.load(Relaxed).then(|| (f32::from_bits(CUSTOM_SCALE.load(Relaxed)) * 100.0).round() as u32)
}

pub fn scale_in_force() -> f32 {
    f32::from_bits(in_force() as u32)
}

fn mode_word(quality: i32) -> &'static str {
    match quality {
        5 => "dlaa",
        2 => "quality",
        1 => "balanced",
        0 => "performance",
        _ => "ultra_performance",
    }
}

fn make_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    kind: Kind,
) -> Option<Feature> {
    let _zone = kelvaroq_tracy::zone!("upscaler: make the feature");
    let mut params = std::ptr::null_mut();
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        once_failed("allocating a parameter map", result);
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    let quality = feature_quality(render, output);
    let auto_exposure = auto_exposure && kind == Kind::Super;
    let flags = inputs::feature_flags(ctx.flags, auto_exposure);
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", render[0]);
    map.set_u32(c"Height", render[1]);
    map.set_u32(c"OutWidth", output[0]);
    map.set_u32(c"OutHeight", output[1]);
    map.set_i32(c"PerfQualityValue", quality);
    map.set_i32(c"DLSS.Feature.Create.Flags", flags);
    map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    super::ngx_memory::give(&map);
    let feature = match kind {
        Kind::Super => {
            for hint in [
                c"DLSS.Hint.Render.Preset.DLAA",
                c"DLSS.Hint.Render.Preset.Quality",
                c"DLSS.Hint.Render.Preset.Balanced",
                c"DLSS.Hint.Render.Preset.Performance",
                c"DLSS.Hint.Render.Preset.UltraPerformance",
                c"DLSS.Hint.Render.Preset.UltraQuality",
            ] {
                map.set_u32(hint, ngx.preset);
            }
            NGX_FEATURE_SUPER_SAMPLING
        }
        Kind::Reconstruction => {
            use crate::presentation::upscale::rr;
            map.set_i32(c"DLSS.Denoise.Mode", rr::DENOISE_MODE_UNIFIED);
            map.set_u32(c"DLSS.Roughness.Mode", rr::ROUGHNESS_PACKED);
            map.set_u32(c"DLSS.Use.HW.Depth", rr::DEPTH_HARDWARE);
            for hint in [
                c"RayReconstruction.Hint.Render.Preset.DLAA",
                c"RayReconstruction.Hint.Render.Preset.Quality",
                c"RayReconstruction.Hint.Render.Preset.Balanced",
                c"RayReconstruction.Hint.Render.Preset.Performance",
                c"RayReconstruction.Hint.Render.Preset.UltraPerformance",
                c"RayReconstruction.Hint.Render.Preset.UltraQuality",
            ] {
                map.set_u32(hint, rr::preset());
            }
            rr::FEATURE
        }
    };
    let mut handle = std::ptr::null_mut();
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the DLSS feature is made");
    let began = std::time::Instant::now();
    let result = unsafe { (ngx.create)(list, feature, params, &mut handle) };
    let made_ms = began.elapsed().as_secs_f64() * 1e3;
    memory("right after the DLSS feature is made");
    if !succeeded(result) || handle.is_null() {
        unsafe { (ngx.destroy)(params) };
        match kind {
            Kind::Super => once_failed("creating the feature", result),
            Kind::Reconstruction => crate::presentation::upscale::rr::refused(result),
        }
        return None;
    }
    CREATED.fetch_add(1, Relaxed);
    MADE_RENDER[0].store(render[0], Relaxed);
    MADE_RENDER[1].store(render[1], Relaxed);
    tracing::info!(
        kind = kind.name(),
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        perf_quality = quality,
        preset = match kind {
            Kind::Super => preset_name(ngx.preset),
            Kind::Reconstruction => crate::presentation::upscale::rr::preset().to_string(),
        },
        flags = format_args!("{flags:#x}"),
        made_ms = format_args!("{made_ms:.0}"),
        "DLSS: feature made"
    );
    let history = history::History::new(kind, ctx.flags, ngx.negate_jitter);
    Some(Feature {
        handle: handle as usize,
        params: params as usize,
        kind,
        render,
        output,
        auto_exposure,
        history,
        lighting: lighting::Filter::new(kind, ctx.flags, ngx.negate_jitter),
    })
}

struct Taken {
    feature: Option<Arc<Feature>>,
    swapped: bool,
    made_here: bool,
    gone: Vec<Arc<Feature>>,
}

fn super_bytes(output: [u32; 2]) -> u64 {
    u64::from(output[0]) * u64::from(output[1]) * 48
}

#[allow(clippy::too_many_arguments)]
fn take_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    kind: Kind,
    render: [u32; 2],
    wanted_render: [u32; 2],
    upscale: [u32; 2],
    auto_exposure: bool,
) -> Taken {
    use crate::presentation::upscale::rr::keeps_spare;
    let fits = |f: &Feature, kind: Kind| {
        f.kind == kind
            && f.output == upscale
            && render[0] <= f.render[0]
            && render[1] <= f.render[1]
            && (kind == Kind::Reconstruction || f.auto_exposure || !auto_exposure)
    };
    let mut taken = Taken { feature: None, swapped: false, made_here: false, gone: Vec::new() };
    let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
    let mut spare = ctx.spare.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|f| fits(f, kind)) {
        taken.feature = slot.clone();
        return taken;
    }
    if spare.as_ref().is_some_and(|f| fits(f, kind)) {
        std::mem::swap(&mut *slot, &mut *spare);
        SWAPPED.fetch_add(1, Relaxed);
        taken.swapped = true;
        taken.feature = slot.clone();
        return taken;
    }
    let asked = (wanted_render, upscale, auto_exposure, kind);
    let mut refused = ctx.refused.lock().unwrap_or_else(|e| e.into_inner());
    if *refused == Some(asked) {
        taken.gone.extend(slot.take());
        return taken;
    }
    taken.made_here = true;
    let made = {
        let _held = lock();
        make_feature(ngx, ctx, list, wanted_render, upscale, auto_exposure, kind)
    };
    *refused = made.is_none().then_some(asked);
    let Some(made) = made.map(Arc::new) else {
        taken.gone.extend(slot.take());
        return taken;
    };
    match slot.replace(made.clone()) {
        Some(old) if old.kind != kind && keeps_spare(0) => taken.gone.extend(spare.replace(old)),
        Some(old) => taken.gone.push(old),
        None => {}
    }
    if kind == Kind::Reconstruction && !spare.as_ref().is_some_and(|f| fits(f, Kind::Super)) && keeps_spare(super_bytes(upscale)) {
        let ahead = {
            let _held = lock();
            make_feature(ngx, ctx, list, wanted_render, upscale, auto_exposure, Kind::Super)
        };
        if let Some(ahead) = ahead {
            tracing::info!("DLSS: Super Resolution's feature made beside Ray Reconstruction's, for a hand-over without a hitch");
            taken.gone.extend(spare.replace(Arc::new(ahead)));
        }
    }
    taken.feature = Some(made);
    taken
}

static SWAPPED: AtomicU64 = AtomicU64::new(0);

fn masks_line(given: This, mapped: bool, transparency: bool, flags: u32) {
    static DISPATCHES: AtomicU64 = AtomicU64::new(0);
    static WITH_REACTIVE: AtomicU64 = AtomicU64::new(0);
    static MAPPED: AtomicU64 = AtomicU64::new(0);
    static WITH_TRANSPARENCY: AtomicU64 = AtomicU64::new(0);
    let n = DISPATCHES.fetch_add(1, Relaxed) + 1;
    WITH_REACTIVE.fetch_add(u64::from(!given.is_null()), Relaxed);
    MAPPED.fetch_add(u64::from(mapped), Relaxed);
    WITH_TRANSPARENCY.fetch_add(u64::from(transparency), Relaxed);
    if n == 1 || n.is_multiple_of(3000) {
        tracing::info!(
            dispatches = n,
            reactive_passed = WITH_REACTIVE.load(Relaxed),
            reactive_to_dlss = MAPPED.load(Relaxed),
            transparency_passed = WITH_TRANSPARENCY.load(Relaxed),
            flags = format_args!("{flags:#x}"),
            "upscaler: the masks the title passes with its dispatches (since the start: its reactive mask passed, \
             passed on to DLSS; its transparency and composition mask passed)"
        );
    }
}

fn input(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    input_resource(list, resource).map(ID3D12Resource::as_raw)
}

pub(crate) fn input_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    resolved_input(list, resource).map(|(texture, _)| texture)
}

fn resolved_input<'a>(list: &crate::host::HostList, resource: This) -> Option<(&'a ID3D12Resource, bool)> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    if resource.is_null() {
        return None;
    }
    let aliased = crate::textures::resource::alias_of(resource).is_some_and(|source| crate::textures::host_copies::alias(list, resource, source));
    #[cfg(feature = "diagnostics")]
    if !aliased
        && let Some(t) = crate::textures::resource::host_resource(resource)
        && crate::textures::host_copies::title_written(t)
    {
        crate::textures::host_copies::used(resource);
    }
    crate::submission::list::uses(list, resource, NON_PIXEL_SHADER_RESOURCE);
    crate::textures::resource::host_resource(resource).map(|texture| (texture, aliased))
}

fn output(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    output_resource(list, resource).map(ID3D12Resource::as_raw)
}

pub(crate) fn output_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const UNORDERED_ACCESS: u32 = 0x8;
    if resource.is_null() {
        return None;
    }
    crate::submission::list::uses(list, resource, UNORDERED_ACCESS);
    let host = crate::textures::resource::host_resource(resource);
    host.inspect(|r| crate::submission::sensitive::upscaler_output(r))
}

fn spatial_dispatch(ctx: &Context, title_list: This, color: This, out: This, render: [u32; 2], upscale: [u32; 2]) -> u32 {
    let mut recorded = false;
    crate::submission::list::with_state(title_list, |list, state| {
        let (Some(color), Some(out)) = (input_resource(list, color), output_resource(list, out)) else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    "upscaler: a dispatch NIS answers recorded nothing; the colour or the output has no host copy, and \
                     the output keeps what it had (said once; counted)"
                );
            }
            return;
        };
        recorded =
            crate::presentation::upscale::spatial::record(list, state, color, out, render, upscale, ctx.flags & FFX_HDR != 0);
    });
    if recorded { FFX_OK } else { FFX_ERROR }
}

pub extern "system" fn dispatch(context: *mut *mut c_void, desc: *const u8) -> u32 {
    let _zone = kelvaroq_tracy::zone!("upscaler: evaluate");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != DISPATCH_UPSCALE {
        once_unknown("dispatch", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    let ctx = unsafe { &*ctx.cast::<Context>() };
    ctx.recovery.dispatch(
        super::recovery::enabled(),
        ctx.answered_by(),
        desc,
        |frame, restart| dispatch_upscale(ctx, frame, restart),
        || ctx.recovery.native(desc),
    )
}

fn dispatch_upscale(ctx: &Context, desc: *const u8, restart: bool) -> u32 {
    let title_list = read::<usize>(desc, 0x10) as This;
    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, out) =
        (resource(0x18), resource(0x48), resource(0x78), resource(0xA8), resource(0x138));
    let reactive = resource(0xD8);
    let jitter = inputs::jitter(
        [read(desc, 0x168), read(desc, 0x16C)],
        ctx.fsr.is_none() && ctx.xess.is_none() && NGX.get().is_some_and(|ngx| ngx.negate_jitter),
    );
    let scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let frame_ms: f32 = read(desc, 0x190);
    let pre_exposure: f32 = read(desc, 0x194);
    let reset_value = read::<u8>(desc, 0x198);
    let reset = reset_value != 0;
    let dispatch_flags: u32 = read(desc, 0x1AC);
    if dispatch_flags != 0 && ctx.fsr.is_none() && ctx.xess.is_none() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(flags = format_args!("{dispatch_flags:#x}"), "DLSS: a dispatch has FidelityFX flags DLSS has no input for (said once)");
        }
    }
    for (i, v) in render.iter().chain(&upscale).enumerate() {
        SIZES[i].store(*v, Relaxed);
    }
    let least = RENDER_WIDTHS[0].fetch_min(render[0], Relaxed);
    let most = RENDER_WIDTHS[1].fetch_max(render[0], Relaxed);
    if least == most && render[0] != least && !ctx.spatial {
        tracing::info!(
            upscaler = ctx.answered_by(),
            mode = mode_word(perf_quality(f32::from_bits(in_force() as u32))),
            render = format_args!("{}x{}", render[0], render[1]),
            render_width_before = least,
            max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
            output = format_args!("{}x{}", upscale[0], upscale[1]),
            "upscaler: the title's render size moves from one dispatch to another (its dynamic resolution); the mode \
             stays the settings' choice (said once a context)"
        );
    }
    {
        let mut j = JITTER.lock().unwrap_or_else(|e| e.into_inner());
        let j = j.get_or_insert([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);
        *j = [j[0].min(jitter[0]), j[1].max(jitter[0]), j[2].min(jitter[1]), j[3].max(jitter[1])];
    }
    jitter_line(jitter, reset);
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                render = format_args!("{}x{}", render[0], render[1]),
                upscale = format_args!("{}x{}", upscale[0], upscale[1]),
                jitter = format_args!("{} {}", jitter[0], jitter[1]),
                motion_scale = format_args!("{} {}", scale[0], scale[1]),
                frame_ms,
                pre_exposure,
                reset,
                exposure_given = !exposure.is_null(),
                upscaler = ctx.answered_by(),
                "upscaler: the title's first upscaler dispatch"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    asked(
        Asked {
            resources: [color, depth, vectors, exposure, out].map(|r| r as usize),
            sizes: [render[0], render[1], upscale[0], upscale[1]],
            reset,
            sound: [pre_exposure.is_finite() && pre_exposure > 0.0, frame_ms.is_finite() && frame_ms > 0.0],
        },
        pre_exposure,
        frame_ms,
    );
    if ctx.spatial {
        return spatial_dispatch(ctx, title_list, color, out, render, upscale);
    }
    if let Some(fsr) = &ctx.fsr {
        return crate::presentation::upscale::fsr::dispatch(fsr, ctx.flags, desc, title_list);
    }
    if let Some(xess) = &ctx.xess {
        return crate::presentation::upscale::xess::dispatch(xess, ctx.flags, desc);
    }
    use road_moire::Outcome;
    let Some(ngx) = NGX.get() else {
        road_moire::record(render, upscale, Outcome::Skipped("no_ngx"));
        return FFX_ERROR;
    };
    if reset {
        crate::presentation::upscale::rr::cut(depth as usize, render);
    }
    let mut outcome = Outcome::Skipped("no_list");
    let mut code = FFX_ERROR;
    let mut ran = false;
    let frame = crate::presentation::framegen::dlssfg::Dispatched {
        depth,
        vectors,
        render,
        upscale,
        vectors_scale: scale,
        jitter,
        reset,
        planes: [read(desc, 0x19C), read(desc, 0x1A0)],
        fov: read(desc, 0x1A4),
        depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
        vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
        vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
    };
    crate::submission::list::with_state(title_list, |list, state| {
        ran = true;
        let _external = list.list.external_section();
        let found = (
            input_resource(list, color),
            input_resource(list, depth),
            input_resource(list, vectors),
            output(list, out),
        );
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            outcome = Outcome::Skipped("missing_resource");
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "DLSS: a dispatch lacks a host resource (false; said once; counted)"
                );
            }
            return;
        };
        let textures = [color, depth, vectors];
        let [color, depth, vectors] = textures.map(ID3D12Resource::as_raw);
        let exposure_given = !exposure.is_null();
        let exposure = input(list, exposure);
        if exposure.is_none() {
            NO_EXPOSURE.fetch_add(1, Relaxed);
        }
        let given = reactive;
        let mask = mask::bind(list, reactive, render);
        let reactive = mask.resource;
        if reactive.is_some() {
            REACTIVE_GIVEN.fetch_add(1, Relaxed);
        }
        let transparency = read::<usize>(desc, 0x108) != 0;
        masks_line(given, reactive.is_some(), transparency, dispatch_flags);
        let running = ctx.feature.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|f| f.kind == Kind::Reconstruction);
        let guides = crate::presentation::upscale::rr::ready(
            list,
            state,
            &crate::presentation::upscale::rr::Dispatch {
                depth: frame.depth,
                render,
                output: upscale,
                planes: frame.planes,
                fov: frame.fov,
                depth_inverted: frame.depth_inverted,
                hdr: ctx.flags & FFX_HDR != 0,
                running,
            },
        );
        crate::diag::card_time::own(list, "layer: DLSS upscaling");
        let marker = crate::diag::gpu_markers::enter_in(list, "DLSS upscaling");
        let raw = list.list.as_raw();
        let wanted_render = [ctx.max_render[0].max(render[0]), ctx.max_render[1].max(render[1])];
        let auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none();
        let availability = guides.as_ref().map(|g| g.step).map_err(|&reason| reason);
        let mut kind = if guides.is_ok() { Kind::Reconstruction } else { Kind::Super };
        let mut taken = take_feature(ngx, ctx, raw, kind, render, wanted_render, upscale, auto_exposure);
        if taken.feature.is_none() && kind == Kind::Reconstruction {
            kind = Kind::Super;
            let again = take_feature(ngx, ctx, raw, kind, render, wanted_render, upscale, auto_exposure);
            taken = Taken { made_here: taken.made_here || again.made_here, gone: [taken.gone, again.gone].concat(), ..again };
        }
        drop(std::mem::take(&mut taken.gone));
        let Some(feature) = taken.feature else {
            outcome = Outcome::CreateFailed(availability);
            if taken.made_here {
                state.after_foreign(list);
            }
            return;
        };
        let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
        let motion_scale = inputs::motion_scale(scale);
        let mut reset_history = false;
        let result = {
            let _held = lock();
            map.set_resource(c"Output", out);
            map.set_resource(c"Depth", depth);
            map.set_resource(c"MotionVectors", vectors);
            map.set_resource(c"ExposureTexture", exposure.unwrap_or(std::ptr::null_mut()));
            map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", reactive.unwrap_or(std::ptr::null_mut()));
            map.set_f32(c"Jitter.Offset.X", jitter[0]);
            map.set_f32(c"Jitter.Offset.Y", jitter[1]);
            map.set_f32(c"MV.Scale.X", motion_scale[0]);
            map.set_f32(c"MV.Scale.Y", motion_scale[1]);
            if let (Kind::Reconstruction, Ok(g)) = (feature.kind, guides.as_ref()) {
                map.set_resource(c"DLSS.Input.DiffuseAlbedo", g.diffuse);
                map.set_resource(c"DLSS.Input.SpecularAlbedo", g.specular);
                map.set_resource(c"GBuffer.Normals", g.normals);
                map.set_resource(c"GBuffer.Roughness", std::ptr::null_mut());
                map.set_pointer(c"WorldToViewMatrix", g.matrices[0].as_ptr().cast());
                map.set_pointer(c"ViewToClipMatrix", g.matrices[1].as_ptr().cast());
            }
            map.set_f32(c"Sharpness", 0.0);
            map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
            map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
            map.set_f32(
                c"DLSS.Pre.Exposure",
                inputs::pre_exposure(pre_exposure, inputs::exposure_guard_on()),
            );
            map.set_f32(c"DLSS.Exposure.Scale", 1.0);
            map.set_f32(c"FrameTimeDeltaInMsec", frame_ms);
            let optional = [exposure_given, !given.is_null(), transparency];
            let view = std::cell::OnceCell::new();
            let sample = || {
                view.get_or_init(|| {
                    history::Sample::new(
                        crate::submission::frame::current(),
                        [color, depth, vectors, out].map(|r| r as usize),
                        &frame,
                        frame_ms,
                        crate::presentation::framegen::dlssfg::camera_now()?,
                    )
                })
                .clone()
            };
            let inputs = lighting::Inputs {
                textures,
                dispatch: &frame,
                flags: dispatch_flags,
                reset: reset_value,
                swapped: taken.swapped || restart,
                optional,
                pre_exposure,
            };
            feature.history.evaluate(
                reset,
                taken.swapped || restart,
                || {
                    if !history::eligible(
                        dispatch_flags,
                        reset_value,
                        pre_exposure,
                        optional,
                        crate::presentation::framegen::dlssfg::requested(),
                    ) {
                        return None;
                    }
                    sample()
                },
                |discard| {
                    reset_history = discard;
                    feature.lighting.evaluate(
                        list,
                        &inputs,
                        discard,
                        sample,
                        |source, reprojected| {
                            map.set_resource(c"Color", source);
                            map.set_i32(c"Reset", i32::from(discard));
                            let result = unsafe {
                                (ngx.evaluate)(
                                    raw,
                                    feature.handle as *const c_void,
                                    map.params,
                                    std::ptr::null(),
                                )
                            };
                            inputs.trace(
                                feature.kind,
                                discard,
                                reactive.is_some(),
                                reprojected,
                                result,
                            );
                            result
                        },
                    )
                },
            )
        };
        drop(mask);
        state.after_foreign(list);
        crate::diag::gpu_markers::exit_in(list, marker);
        let reconstructed = feature.kind == Kind::Reconstruction;
        outcome = Outcome::Evaluated {
            guides: availability,
            kind: feature.kind,
            feature_render: feature.render,
            result,
            jitter,
            motion_scale,
            reset: reset_history,
        };
        list.hold(Box::new(feature));
        if reconstructed {
            crate::presentation::upscale::rr::evaluated(succeeded(result), result);
        }
        if succeeded(result) {
            EVALUATED.fetch_add(1, Relaxed);
            RESETS.fetch_add(u64::from(reset), Relaxed);
            code = FFX_OK;
            crate::presentation::upscale::sharpen::record(
                list,
                state,
                out,
                ctx.flags & FFX_HDR != 0,
                DLSS,
            );
            if reconstructed {
                crate::presentation::upscale::rr::show(list, state, out, render, upscale);
            }
            crate::presentation::framegen::dlssfg::dispatched(list, title_list, &frame);
        } else {
            once_failed("evaluating", result);
        }
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                list = format_args!("{:#x}", title_list as usize),
                "DLSS: a dispatch recorded nothing; the list the title named has no host list, and the output keeps \
                 what it had (said once; counted)"
            );
        }
    }
    road_moire::record(render, upscale, outcome);
    code
}

unsafe impl Send for Feature {}
unsafe impl Sync for Feature {}

#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if NGX.get().is_none() && !crate::presentation::upscale::fsr::ready() && !crate::presentation::upscale::xess::ready() {
        return;
    }
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    let jitter = JITTER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let jitter = jitter.map_or("none".to_owned(), |j| format!("x {:.3}..{:.3}, y {:.3}..{:.3}", j[0], j[1], j[2], j[3]));
    let s: Vec<u32> = SIZES.iter().map(|v| v.load(Relaxed)).collect();
    let pre = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner()).take();
    let pre = pre.map_or("none".to_owned(), |(p, bad)| format!("{}..{}, {bad} not finite", p[0], p[1]));
    let fsr = crate::presentation::upscale::fsr::report(frames);
    let xess = crate::presentation::upscale::xess::report(frames);
    tracing::debug!(
        "  upscaler (KELVAROQ_UPSCALER) per frame: DLSS {:.2} evaluated, {:.2} failed, {:.2} resets, {:.2} dispatches \
         with nothing recorded (no host list or resource), {:.2} without an exposure texture; {fsr}; {xess}; queries {:.2} \
         phase counts, {:.2} jitters, {:.2} memory, {:.2} other; jitter passed {jitter}; pre-exposure passed {pre}; \
         last render {}x{}, output {}x{}; since the start {} DLSS features made, {} released, {} mode picks changed",
        per(&EVALUATED),
        per(&FAILED),
        per(&RESETS),
        per(&SKIPPED),
        per(&NO_EXPOSURE),
        per(&QUERIES[0]),
        per(&QUERIES[1]),
        per(&QUERIES[2]),
        per(&QUERIES[3]),
        s[0],
        s[1],
        s[2],
        s[3],
        CREATED.load(Relaxed),
        RELEASED.load(Relaxed),
        FORCED.load(Relaxed),
    );
}
