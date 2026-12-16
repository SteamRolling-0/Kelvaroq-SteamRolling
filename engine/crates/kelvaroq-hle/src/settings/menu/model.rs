// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{
    Opt, State,
    bindings::{self, Action},
    lang::{self, Choice},
    locale,
    padmap::{self, PadMap},
    profile,
};
use kelvaroq_game::settings::{TakesEffect, Target};
use kelvaroq_gpu::overlay::{
    menu::{Control, Line},
    perf,
};
use kelvaroq_gpu::presentation::{
    display::tearing,
    framegen::{
        automatic, dlssfg,
        offer::{self, Multiplier},
        unlocker::{self, RouteState},
        xefg_mfg,
    },
    hdr,
    low_latency::Row as LatencyRow,
    reflex,
    upscale::{
        dlss,
        ffx::{FSR4_NOT_OFFERED, Fsr4},
        rr::{self, Reason as RrReason},
        sharpen,
    },
};
use super::super::profile_text::{MenuOpen, PadEffectSettings, PromptStyle};
use crate::modules::input::gameinput::{Family, kbm_ignore, last_family};
use crate::modules::media::{audio::{self, Latency}, audio_endpoint::{self, Channels}, session};
use crate::population;
use kelvaroq_gpu::memory::pager::texture_budget;
use kelvaroq_gpu::textures::anisotropy;
use crate::framewarp;

pub(super) mod card;
mod binding_help;
mod fg_reason;
mod mfg_driver;
use fg_reason::{
    FG_ROUTE_ENV, dlss_missing, fg_route_env, fg_route_shown, generator_reason, none_offered, route_fallback_text,
    route_run_text,
};
mod screen_effects;

pub(super) fn tr(key: &str) -> String {
    ASKED.with(|asked| {
        if let Some(keys) = asked.borrow_mut().as_mut() {
            keys.push(key.to_owned());
        }
    });
    locale::text(lang::current(), key).into()
}

thread_local! {
    static ASKED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn asked<T>(work: impl FnOnce() -> T) -> (T, Vec<String>) {
    let before = ASKED.with(|asked| asked.borrow_mut().replace(Vec::new()));
    let out = work();
    let keys = ASKED.with(|asked| std::mem::replace(&mut *asked.borrow_mut(), before)).unwrap_or_default();
    (out, keys)
}

fn prompt_key(style: PromptStyle) -> &'static str {
    match style {
        PromptStyle::Auto => "menu.prompts.auto",
        PromptStyle::Xbox => "menu.prompts.xbox",
        PromptStyle::PlayStation => "menu.prompts.playstation",
        PromptStyle::Keyboard => "menu.prompts.keyboard",
    }
}

pub(super) const TABS: [&str; 9] = [
    "menu.page.image",
    "menu.page.upscaling",
    "menu.page.raytracing",
    "menu.page.game",
    "menu.page.panel",
    "menu.page.controls",
    "menu.page.language",
    "menu.page.sound",
    "about",
];

pub(super) const SEARCH: usize = TABS.len();

pub(super) const CHANNELS: [Channels; 4] = [Channels::Auto, Channels::Stereo, Channels::Surround51, Channels::Surround71];
pub(super) const LATENCIES: [Latency; 3] = [Latency::Auto, Latency::Low, Latency::Safe];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    Setting(usize),
    Missing(&'static str),
    Display,
    Tearing,
    Aspect,
    Shape,
    WideUi,
    Console,
    Preset,
    Vram,
    AliasShare,
    TextureBudget,
    Anisotropy,
    DlssSharpener,
    Perf,
    View,
    SimpleClose,
    SimpleBackground,
    Opacity,
    PanelScale,
    Section(usize),
    Recommended,
    Restart,
    Reset,
    Corner,
    SimpleTopCenter,
    CycleKey,
    Hotkey,
    ShaderBadge,
    PrepOverlay,
    BenchSize,
    BenchPlace,
    Measure,
    Bind(Action),
    KeyContext,
    KeyLayout,
    NativeKbm,
    ResetKeys,
    PadHeading,
    PadButton(padmap::Button),
    ResetPad,
    IgnoreKbm,
    MouseEnabled,
    MouseSensitivity,
    MouseInvert,
    WheelInvert,
    WheelZoom,
    VehicleCamera,
    PadMenu,
    Prompts,
    PadTriggers,
    PadIntensity,
    PadLight,
    PadHaptics,
    PadVibration,
    Language(Choice),
    SoundDevice,
    SoundVolume,
    SoundMute,
    SoundChannels,
    SoundLatency,
    Unavailable(u8),
    Heading(usize),
    Kicker(&'static str),
    RenderAt,
    RenderLine,
    Limiter,
    Dlc,
    DlcAddon(u8),
    DlssFgRoute,
    XefgMfg,
    RayTracing,
    RtOffLight,
    ScreenEffect(u8),
    FgAuto,
    CapFrames,
    DlssRr,
    AntiLag,
    FrameWarp,
    FrameWarpReach,
    FrameWarpEdges,
    Apply,
    Hdr,
    HdrPeak,
    HdrPaper,
    HdrBlack,
    Priority,
    Cores,
    Ecores,
    PipelineWorkers,
    KeepAwake,
    MfgUnlocker,
}

static UNAVAILABLE_OPEN: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

pub(super) fn unavailable_open(page: usize) -> bool {
    UNAVAILABLE_OPEN.load(std::sync::atomic::Ordering::Relaxed) & (1 << page) != 0
}

pub(super) fn toggle_unavailable(page: usize) {
    UNAVAILABLE_OPEN.fetch_xor(1 << page, std::sync::atomic::Ordering::Relaxed);
}

fn render_at(output: [u32; 2], render: [u32; 2]) -> String {
    let part = if output[0] > 0 { (f64::from(render[0]) * 100.0 / f64::from(output[0])).round() as u32 } else { 100 };
    locale::format(&tr("menu.render_at"), &[&format!("{} \u{d7} {}", render[0], render[1]), &part.to_string()])
}

fn render_line(output: [u32; 2], render: [u32; 2]) -> String {
    locale::format(&tr("menu.render_line"), &[&format!("{} \u{d7} {}", output[0], output[1]), &render_at(output, render)])
}

fn render_modes() -> String {
    let sizes = kelvaroq_gpu::presentation::upscale::dlss::render_by_mode();
    let names = ["DLAA".to_owned(), tr("choice.quality"), tr("choice.balanced"), tr("choice.performance"), tr("choice.ultra_performance")];
    let mut list: Vec<String> = names.iter().zip(sizes).map(|(name, [w, h])| format!("{name} {w} \u{d7} {h}")).collect();
    if super::scale::enabled() {
        let [w, h] = dlss::output_size();
        let (rw, rh) = dlss::render_size_for(w as i32, h as i32, 0.77);
        list.insert(1, format!("{} {rw} \u{d7} {rh}", tr("choice.ultra_quality")));
    }
    locale::format(&tr("menu.render_modes"), &[&list.join(" \u{b7} ")])
}

fn with_render_size(key: &str, label: String, choice: &str) -> String {
    if key != "scaling_mode" {
        return label;
    }
    let Some((a, b)) = choice.split_once('/') else { return label };
    let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) else { return label };
    if b == 0 {
        return label;
    }
    let [w, h] = kelvaroq_gpu::presentation::upscale::dlss::output_size();
    format!("{label} \u{b7} {} \u{d7} {}", w * a / b, h * a / b)
}

fn gigabytes(mib: u64) -> String {
    choice_label(&format!("{:.1}", mib as f64 / 1024.0))
}

pub(super) fn choice_label(v: &str) -> String {
    match v {
        "off" | "on" => tr(v),
        "dynamic" => tr("fg.dynamic"),
        "dlss" | "fsr" => v.to_uppercase(),
        "xess" => "XeSS".into(),
        _ if multiplier_word(v).is_some() => multiplier_word(v).unwrap_or_default(),
        _ if v.parse::<f64>().is_ok() => {
            if lang::current().comma() {
                v.replace('.', ",")
            } else {
                v.into()
            }
        }
        _ => {
            let word = tr(&format!("choice.{}", v.replace(' ', "_")));
            if word.is_empty() { v.into() } else { word }
        }
    }
}

const PICTURE: [&str; 9] = [
    "resolution",
    "frame_rate",
    "scaling_mode",
    "taa",
    "motion_blur",
    "motion_blur_limit",
    "motion_blur_scale",
    "gamma",
    "sync_interval",
];

fn frame_generation_offered() -> bool {
    dlss::native_at_start()
        || card::preview()
        || (*kelvaroq_gpu::overlay::adapter::ENABLED && kelvaroq_gpu::presentation::framegen::xefg::offered().is_some())
        || dlssfg::offered_by(dlssfg::Generator::Dlss).is_ok()
        || dlssfg::offered_by(dlssfg::Generator::Fsr).is_ok()
}

pub(super) fn items(s: &State, page: usize) -> Vec<Item> {
    items_with(s, page, frame_generation_offered())
}

fn items_with(s: &State, page: usize, fg_offered: bool) -> Vec<Item> {
    use Item::*;
    if page == SEARCH {
        return s.menu.search.as_ref().map_or_else(Vec::new, |found| found.rows.clone());
    }
    let mut list = Vec::new();
    if page == 0 {
        list.extend([Display, Aspect]);
        if tearing::offered() {
            list.push(Tearing);
        }
        list.extend([Shape, WideUi]);
        list.extend_from_slice(hdr_rows(hdr_shown()));
        list.push(Console);
    }
    if page == 1 {
        list.extend([Kicker("menu.render_kicker"), RenderLine]);
    }
    if page == 2 {
        list.push(RayTracing);
        let next = s.menu.launch.unwrap_or_else(super::editor::startup);
        let tier = kelvaroq_gpu::raytracing::structures::device_tier();
        if rt_off_light_visible(next.rt_off, tier) {
            list.push(RtOffLight);
        }
    }
    let picked = |key: &str, text: &str| {
        s.opts.iter().enumerate().any(|(i, o)| o.def.key == key && wanted(s, i).is_some_and(|k| o.def.choices[k].text == text))
    };
    let custom = picked("upscaler_mode", "custom");
    let own_upscaler = picked("upscaler", "off");
    let mut world = Vec::new();
    for (i, o) in s.opts.iter().enumerate() {
        let key = o.def.key;
        let p = match key {
            "reflex" if !card::latency_visible() => continue,
            "draw_distance" | "crowd_density" | "traffic_density" => {
                if page == 0 {
                    world.push(Setting(i));
                }
                continue;
            }
            "resolution"
            | "frame_rate"
            | "texture_detail"
            | "directional_shadow_quality"
            | "local_shadow_quality"
            | "volumetrics_quality"
            | "manual_mip_bias" => 0,
            "upscaler_sharpening" if own_upscaler => continue,
            "upscaler" | "upscaler_mode" | "upscaler_sharpening" | "frame_generation" | "frame_generator" | "reflex" => 1,
            "render_scale" if custom => 1,
            "render_scale" => continue,
            "scaling_mode" if own_upscaler => 1,
            "scaling_mode" => continue,
            k if k.starts_with("rt_") || matches!(k, "reflection_quality" | "bvh_quality") => 2,
            _ => 3,
        };
        if p == page {
            if key == "resolution" {
                list.push(Kicker("menu.output_kicker"));
                list.push(Setting(i));
                list.push(RenderAt);
                continue;
            }
            list.push(Setting(i));
            if key == "frame_rate" && kelvaroq_gpu::submission::frame::cap_frames_offered() {
                list.push(CapFrames);
            }
            if key == "texture_detail" {
                list.extend([TextureBudget, Anisotropy]);
            }
            if key == "upscaler_sharpening" && dlss_chosen(s) {
                list.push(DlssSharpener);
            }
            if key == "frame_generator" && card::mfg_unlocker_visible() {
                list.push(MfgUnlocker);
            }
            if key == "frame_generator" && card::route_visible() {
                list.push(DlssFgRoute);
            }
            if key == "frame_generator" && xefg_mfg_shown() && xefg_mfg_applies(picked("frame_generator", "xess")) {
                list.push(XefgMfg);
            }
            if key == "frame_generator" && fg_offered {
                list.push(FgAuto);
            }
        }
    }
    if page == 0 {
        list.push(Kicker(screen_effects::KICKER));
        list.extend(screen_effects::rows());
    }
    if !world.is_empty() {
        list.push(Kicker("menu.world_kicker"));
        list.extend(world);
    }
    let missing: &[&str] = match page {
        0 => &[
            "panel.lod_bias",
            "panel.adapter",
            "panel.toggles.4",
            "panel.toggles.0",
            "panel.toggles.3",
        ],
        2 => &["panel.toggles.1", "panel.toggles.2"],
        3 => &["panel.skip_intro"],
        _ => &[],
    };
    let unavailable: Vec<Item> = missing.iter().copied().map(Missing).collect();
    if page == 3 {
        list.extend([Kicker("menu.performance_kicker"), Priority, Cores, Ecores, PipelineWorkers, KeepAwake]);
        list.extend([Kicker("menu.dlc"), Dlc]);
        list.extend((0..super::super::addons::FREE.len() as u8).map(DlcAddon));
    }
    if page == 1 {
        upscaling_blocks(s, &mut list);
    }
    if (page == 3 && !s.menu.by_quit)
        || (page <= 3 && list.iter().any(|&item| waits_for_launch(s, item)))
    {
        list.push(Restart);
    }
    match page {
        0 => list.extend([Vram, AliasShare, Recommended, Reset]),
        4 => {
            list.push(Perf);
            if kelvaroq_gpu::overlay::limiter::enabled() {
                list.push(Limiter);
            }
            list.push(View);
            if crate::settings::profile_text::simple_close_enabled() {
                list.push(SimpleClose);
            }
            list.push(Corner);
            if super::super::profile_text::band_enabled() {
                list.push(SimpleTopCenter);
            }
            if *profile::SIMPLE_BACKGROUND {
                list.push(SimpleBackground);
            }
            list.extend([
                Opacity,
                PanelScale,
                CycleKey,
                Hotkey,
                ShaderBadge,
                PrepOverlay,
                BenchSize,
                BenchPlace,
            ]);
            if kelvaroq_gpu::diag::session::available() {
                list.push(Measure);
            }
            list.extend((0..profile::SECTIONS.len()).map(Section));
        }
        5 => {
            if crate::modules::input::gameinput::native::wanted() {
                list.push(NativeKbm);
            }
            list.push(KeyLayout);
            if bindings::contexts_on() {
                list.push(KeyContext);
            }
            list.extend(Action::ALL.map(Bind));
            list.push(ResetKeys);
            list.push(IgnoreKbm);
            list.extend([MouseEnabled, MouseSensitivity, MouseInvert, WheelInvert, WheelZoom, VehicleCamera]);
            list.extend([PadMenu, Prompts, PadTriggers, PadIntensity, PadLight, PadHaptics, PadVibration]);
            list.push(PadHeading);
            list.extend(padmap::Button::ALL.map(PadButton));
            list.push(ResetPad);
        }
        6 => list.extend(Choice::offered().map(Language)),
        7 => list.extend([SoundDevice, SoundVolume, SoundMute, SoundChannels, SoundLatency]),
        _ => {}
    }
    if !unavailable.is_empty() {
        list.push(Unavailable(unavailable.len() as u8));
        if unavailable_open(page) {
            list.extend(unavailable);
        }
    }
    if !s.menu.explicit
        && let Some(at) = list.iter().position(|item| matches!(item, Setting(i) if s.menu.staged.get(*i).is_some()))
    {
        list.insert(at + 1, Apply);
    }
    list
}

pub(super) fn held_row(item: Item) -> bool {
    if item == Item::CapFrames {
        return !rate_at_once();
    }
    matches!(
        item,
        Item::Aspect
            | Item::Tearing
            | Item::Shape
            | Item::WideUi
            | Item::Hdr
            | Item::HdrPeak
            | Item::HdrPaper
            | Item::HdrBlack
            | Item::Console
            | Item::Preset
            | Item::Vram
            | Item::AliasShare
            | Item::TextureBudget
            | Item::Anisotropy
            | Item::DlssSharpener
            | Item::RayTracing
            | Item::RtOffLight
            | Item::ScreenEffect(_)
            | Item::DlssFgRoute
            | Item::XefgMfg
            | Item::FgAuto
            | Item::DlssRr
            | Item::AntiLag
            | Item::Dlc
            | Item::DlcAddon(_)
            | Item::Priority
            | Item::Cores
            | Item::Ecores
            | Item::PipelineWorkers
            | Item::KeepAwake
            | Item::MfgUnlocker
    )
}

pub(super) fn row_choices(s: &State, item: Item) -> Option<(Vec<String>, usize)> {
    use super::editor;
    use kelvaroq_gpu::presentation::display::{Aspect, aspect};
    if !held_row(item) {
        return None;
    }
    let l = s.menu.launch.unwrap_or_else(editor::startup);
    Some(match item {
        Item::Console => (vec![tr("menu.hint.default"), tr("panel.consoles.0"), tr("panel.consoles.1")], l.console),
        Item::Preset => (
            editor::PRESETS
                .iter()
                .map(|&p| match p {
                    "default" => tr("menu.hint.default"),
                    "recommended" => tr("menu.dlss_preset.recommended"),
                    letter => letter.to_uppercase(),
                })
                .collect(),
            l.preset,
        ),
        Item::Vram => {
            let limits = vram_limits(l.limit);
            let now = limits.iter().position(|&mib| mib == l.limit).unwrap_or(0);
            let names = limits
                .into_iter()
                .map(|mib| {
                    if *kelvaroq_gpu::memory::card_budget::limits::WIDE {
                        card::limit_name(mib)
                    } else if *kelvaroq_gpu::overlay::adapter::ENABLED {
                        card::memory_row(mib).1
                    } else if mib == 0 {
                        tr("menu.hint.default")
                    } else {
                        gigabytes(mib)
                    }
                })
                .collect();
            (names, now)
        }
        Item::AliasShare => {
            ((0..editor::ALIAS_SHARES.len()).map(|k| tr(&format!("panel.alias_shares.{k}"))).collect(), l.alias_share)
        }
        Item::TextureBudget => (
            texture_budget::WORDS.iter().map(|w| tr(&format!("texture_budget.{w}"))).collect(),
            texture_budget::WORDS.iter().position(|&w| w == l.texture_budget.word()).unwrap_or(0),
        ),
        Item::Anisotropy => (anisotropy_names(), anisotropy::wanted().index()),
        Item::Aspect => ((0..Aspect::ALL.len()).map(|k| tr(&format!("panel.aspects.{k}"))).collect(), aspect().index()),
        Item::DlssRr => (vec![tr("off"), tr("on")], usize::from(super::reconstruction::asked())),
        _ => match detail_in_force(s, item).line.control {
            Control::Choices { names, picked } => (names.into_iter().map(|(name, _)| name).collect(), picked),
            _ => return None,
        },
    })
}

pub(super) fn vram_limits(saved: u64) -> Vec<u64> {
    let mut limits = kelvaroq_gpu::memory::card_budget::limits::menu_steps();
    if let Err(at) = limits.binary_search(&saved) {
        limits.insert(at, saved);
    }
    limits
}

pub(super) fn with_held(s: &State, item: Item, mut d: Detail) -> Detail {
    if !s.menu.explicit {
        return d;
    }
    let held = match item {
        Item::Setting(i) => s.menu.staged.get(i).is_some(),
        _ => match s.menu.staged.row(item) {
            Some(k) => {
                match &mut d.line.control {
                    Control::Choices { names, picked } if k < names.len() => *picked = k,
                    Control::Step => {
                        if let Some(name) = row_choices(s, item).and_then(|(names, _)| names.into_iter().nth(k)) {
                            d.line.value = name;
                        }
                    }
                    _ => {}
                }
                true
            }
            None => false,
        },
    };
    if held {
        d.line.badge = tr("menu.badge.held");
        d.status = if d.status.is_empty() { tr("menu.apply.held") } else { format!("{} \u{b7} {}", d.status, tr("menu.apply.held")) };
        d.later = true;
    }
    d
}

pub(super) fn held_summary(s: &State) -> String {
    let settings = s.opts.iter().enumerate().filter_map(|(i, o)| {
        s.menu.staged.get(i).map(|pick| format!("{} \u{2192} {}", title_text(o, false), pick_label(s, o, pick)))
    });
    let rows = s.menu.staged.rows().filter_map(|(item, k)| {
        let label = detail_in_force(s, item).line.label;
        let name = row_choices(s, item)?.0.into_iter().nth(k)?;
        Some(format!("{label} \u{2192} {name}"))
    });
    settings.chain(rows).collect::<Vec<_>>().join(" \u{b7} ")
}

pub(super) fn waits_anywhere(s: &State) -> bool {
    (0..=3).any(|page| items(s, page).into_iter().any(|item| waits_for_launch(s, item)))
}

fn rr_shown(dlss_chosen: bool, out: bool) -> bool {
    dlss_chosen && !out
}

fn rr_out(locked: Option<RrReason>) -> bool {
    matches!(locked, Some(RrReason::NoDlss | RrReason::ModelMissing))
}

fn frame_warp_rows(on: bool) -> &'static [Item] {
    if on {
        &[Item::FrameWarp, Item::FrameWarpReach, Item::FrameWarpEdges]
    } else {
        &[Item::FrameWarp]
    }
}

fn degrees(tenths: u32) -> String {
    format!(
        "{}\u{b0}",
        choice_label(&format!("{}.{}", tenths / 10, tenths % 10))
    )
}

fn edges_name(edges: framewarp::Edges) -> String {
    tr(&format!("menu.frame_warp_edges.{}", edges.word()))
}

fn frame_warp_status(state: framewarp::Standing) -> Option<String> {
    (state != framewarp::Standing::Off)
        .then(|| tr(&format!("menu.frame_warp.state.{}", state.word())))
}

fn upscaling_blocks(s: &State, list: &mut Vec<Item>) {
    upscaling_blocks_with(s, list, !card::preview() && rr_out(rr::locked()));
}

fn upscaling_blocks_with(s: &State, list: &mut Vec<Item>, no_dlss: bool) {
    const GENERATION: [&str; 3] = ["frame_generation", "frame_generator", "reflex"];
    let generation = |item: &Item| match item {
        Item::Setting(i) => GENERATION.contains(&s.opts[*i].def.key),
        Item::MfgUnlocker | Item::DlssFgRoute | Item::XefgMfg | Item::FgAuto | Item::AntiLag => true,
        _ => false,
    };
    let (mut frames, mut rows): (Vec<Item>, Vec<Item>) = list.drain(..).partition(generation);
    if !kelvaroq_gpu::presentation::low_latency::one_row()
        && card::amd()
        && (card::preview() || kelvaroq_gpu::presentation::antilag::unavailable().is_none()
            || (kelvaroq_gpu::presentation::antilag::reporting() && kelvaroq_gpu::presentation::antilag::state().is_some()))
    {
        frames.push(Item::AntiLag);
    }
    if card::frame_warp_visible() {
        frames.extend_from_slice(frame_warp_rows(framewarp::setting()));
    }
    let dlss_chosen = dlss_chosen(s);
    if dlss_chosen {
        rows.push(Item::Preset);
    }
    if rr_shown(dlss_chosen, no_dlss) {
        rows.push(Item::DlssRr);
    }
    if !frames.is_empty() {
        rows.push(Item::Kicker("panel.frame_generation"));
        rows.extend(frames);
    }
    *list = rows;
}

pub(super) fn dlss_chosen(s: &State) -> bool {
    let picked = s.opts.iter().enumerate().any(|(i, o)| {
        o.def.key == "upscaler" && wanted(s, i).is_none_or(|k| o.def.choices[k].text == "dlss")
    });
    picked && card::dlss_lock().is_none()
}

pub(super) fn sharpening_on(s: &State) -> bool {
    s.opts
        .iter()
        .position(|o| o.def.key == "upscaler_sharpening")
        .is_some_and(|i| {
            let o = &s.opts[i];
            match &o.env {
                Some((_, value)) => *value > 0.0,
                None => wanted(s, i).is_some_and(|k| o.def.choices[k].value > 0.0),
            }
        })
}

pub(super) fn wanted(s: &State, i: usize) -> super::super::Pick {
    s.menu.staged.get(i).unwrap_or(s.opts[i].wanted)
}

pub(super) fn view(s: &State, i: usize) -> Opt {
    let mut o = s.opts[i].clone();
    o.wanted = wanted(s, i);
    if o.def.target == Target::Reflex
        && let Some(row) = card::latency_row()
    {
        let next = s.menu.launch.unwrap_or_else(super::editor::startup).vendor_latency;
        let allowed = kelvaroq_gpu::presentation::antilag::allowed();
        if card::latency_shows_off(row, card::latency_waits(row), next, allowed) {
            o.wanted = o.def.choices.iter().position(|c| c.value == 0.0);
        }
    }
    o
}

pub(super) fn latency_pick(s: &State, i: usize, to: super::super::Pick) -> Option<(bool, bool)> {
    let def = s.opts[i].def;
    if def.target != Target::Reflex {
        return None;
    }
    let row = card::latency_row()?;
    let level = to.is_none_or(|k| def.choices[k].value != 0.0);
    let lift = level && row == LatencyRow::AntiLag && !kelvaroq_gpu::presentation::antilag::allowed();
    Some((level, lift))
}

pub(super) fn heavy(s: &State, i: usize) -> bool {
    let o = &s.opts[i];
    match o.when(s.live) {
        TakesEffect::Reset => true,
        TakesEffect::Now => matches!(o.def.target, Target::FrameGeneration | Target::FrameGenerator),
        TakesEffect::Start(_) => false,
    }
}

pub(super) fn listed(o: &Opt) -> bool {
    !slider(o) && !(o.def.choices.len() <= 4 && o.def.choices.iter().all(|c| c.text.len() <= 8))
}

pub(super) fn list_picks(o: &Opt) -> Vec<super::super::Pick> {
    list_picks_with(o, super::super::frame_rate_20_offered())
}

fn list_picks_with(o: &Opt, offered: bool) -> Vec<super::super::Pick> {
    let mut values: Vec<usize> =
        (0..o.def.choices.len()).filter(|&k| !super::super::withdrawn(o.def, o.def.choices[k].value, offered)).collect();
    values.sort_by(|&a, &b| rank(o, a).total_cmp(&rank(o, b)));
    std::iter::once(None).chain(values.into_iter().map(Some)).collect()
}

fn rank(o: &Opt, k: usize) -> f64 {
    let c = &o.def.choices[k];
    match o.def.target {
        Target::OutputSize { .. } => {
            let (w, h) = kelvaroq_game::settings::unpack_size(c.value);
            f64::from(w) * f64::from(h)
        }
        Target::UpscalerScale if c.value <= 0.0 => f64::INFINITY,
        Target::TextureDetail => -c.value,
        _ => match c.text.split_once('/').map(|(a, b)| (a.parse::<f64>(), b.parse::<f64>())) {
            Some((Ok(a), Ok(b))) if b > 0.0 => a / b,
            _ => c.value,
        },
    }
}

pub(super) fn pick_label(s: &State, o: &Opt, pick: super::super::Pick) -> String {
    match pick {
        None => tr("menu.hint.default"),
        Some(k) => {
            let text = o.def.choices[k].text;
            with_render_size(o.def.key, choice_words(s, o.def.key, text), text)
        }
    }
}

pub(super) fn choice_words(s: &State, key: &str, text: &str) -> String {
    if key == "upscaler_sharpening" {
        return sharpen_words(text);
    }
    if key != "upscaler_mode" || text != "dlaa" {
        return choice_label(text);
    }
    let upscaler = s.opts.iter().position(|o| o.def.key == "upscaler");
    let chosen = upscaler.and_then(|i| wanted(s, i).map(|k| s.opts[i].def.choices[k].text));
    if chosen.is_none_or(|text| text == "dlss") && card::dlss_lock().is_none() {
        choice_label(text)
    } else {
        tr("choice.native_aa")
    }
}

pub(super) enum Driver {
    After(String),
    Alone(String),
}

pub(super) fn driver_status(target: Target) -> Driver {
    match target {
        Target::Upscaler | Target::UpscalerScale | Target::RenderScale => {
            if let Some(replaced) = dlss::title_aa_in_place_of() {
                return Driver::After(title_aa_words(replaced));
            }
            match dlss::standing() {
                Some(st) if st.waits.is_some() => Driver::Alone(standing_words(&st)),
                Some(st) => Driver::After(standing_words(&st)),
                None => Driver::After(dlss::status()),
            }
        }
        Target::Reflex if card::latency_row() == Some(LatencyRow::AntiLag) => {
            Driver::After(card::anti_lag_status())
        }
        Target::TextureDetail => Driver::After(texture_words(
            kelvaroq_gpu::memory::card_budget::small_profile::step(),
            super::super::ours_status(target),
        )),
        _ => Driver::After(super::super::ours_status(target)),
    }
}

fn texture_words(levels: u8, own: String) -> String {
    if levels == 0 {
        return own;
    }
    let step = format!("{levels}/{}", kelvaroq_gpu::memory::card_budget::small_profile::most());
    let said = locale::format(&tr("texture.status.small_profile"), &[&step, &tr("choice.full")]);
    if own.is_empty() { said } else { format!("{said} {own}") }
}

pub(super) fn title_aa_words(replaced: u32) -> String {
    title_aa_for(replaced, kelvaroq_gpu::device::console::current())
}

fn title_aa_for(replaced: u32, console: kelvaroq_gpu::device::console::Console) -> String {
    if console == kelvaroq_gpu::device::console::Console::SeriesS && replaced == dlss::DLSS {
        return format!("DLAA → {} (Series S)", tr("panel.title_labels.3"));
    }
    if replaced == dlss::DLSS {
        locale::format(&tr("upscaler.status.title_aa"), &["DLAA"])
    } else {
        tr("upscaler.status.title_aa_native")
    }
}

pub(super) fn with_driver(own: String, driver: Driver) -> String {
    match driver {
        Driver::After(said) | Driver::Alone(said) if said.is_empty() => own,
        Driver::Alone(said) => said,
        Driver::After(said) if own.is_empty() => said,
        Driver::After(said) => format!("{own} \u{b7} {said}"),
    }
}

pub(super) fn standing_words(st: &dlss::Standing) -> String {
    if let Some(live) = st.waits {
        return tr(if live { "upscaler.status.waits" } else { "menu.status.next" });
    }
    let mut said = Vec::new();
    if let Some((upscaler, version)) = &st.answers {
        let base = match *upscaler {
            dlss::DLSS => "DLSS",
            dlss::XESS => "XeSS",
            _ => "FSR",
        };
        let mut name = version.as_ref().map_or_else(|| base.to_owned(), |v| format!("{base} {v}"));
        if *upscaler == dlss::FSR
            && let Some(served) = kelvaroq_gpu::presentation::upscale::fsr::served()
        {
            let from = tr(if served.from_driver { "upscaler.status.driver" } else { "upscaler.status.package" });
            name = format!("{name} ({from})");
        }
        let key = if st.for_frame_generation { "upscaler.status.for_fg" } else { "upscaler.status.answers" };
        said.push(locale::format(&tr(key), &[&name]));
        if *upscaler == dlss::FSR {
            let fsr4 = kelvaroq_gpu::presentation::upscale::fsr::fsr4();
            if fsr4.reason_id.is_some()
                && let Some(note) = fsr4_words(&fsr4, offer::tier() == offer::Tier::Amd)
            {
                said.push(note);
            }
        }
    }
    if let Some(([w, h], most)) = st.held {
        let part = format!("{:.0}", most * 100.0);
        said.push(locale::format(&tr("upscaler.status.held"), &[&format!("{w} \u{d7} {h}"), &part]));
    }
    said.join(" \u{b7} ")
}

fn fsr4_words(fsr4: &Fsr4, amd: bool) -> Option<String> {
    if !amd || fsr4.reason_id != Some(FSR4_NOT_OFFERED) {
        return None;
    }
    let served = fsr4.served.as_ref()?;
    Some(locale::format(&tr("upscaler.status.fsr4_not_offered"), &[&format!("FSR {served}")]))
}

fn sharpen_words(text: &str) -> String {
    let strength = if text == "off" { 0.0 } else { text.parse::<f64>().unwrap_or(0.0) };
    format!("{}", (strength * 10.0).round() as u32)
}

pub(super) fn hdr_line(space: Option<kelvaroq_gpu::presentation::display::OutputSpace>) -> String {
    locale::format(&tr("menu.hdr.output"), &[space.map_or("\u{2014}", |space| space.word())])
}

fn hdr_state(
    space: Option<kelvaroq_gpu::presentation::display::OutputSpace>,
    screen: hdr::ScreenHdr,
    refused: bool,
) -> String {
    let mut said = vec![hdr_line(space)];
    if refused {
        said.push(tr("menu.hdr.refused"));
    }
    match screen {
        hdr::ScreenHdr::On(peak) => said.push(locale::format(&tr("menu.hdr.windows_on"), &[&nits(peak)])),
        hdr::ScreenHdr::Off => said.push(tr("menu.hdr.windows_off")),
        hdr::ScreenHdr::Unable => said.push(tr("menu.hdr.unable")),
        hdr::ScreenHdr::Unknown => {}
    }
    said.join(" \u{b7} ")
}

fn nits(value: f32) -> String {
    (value.round().max(0.0) as u32).to_string()
}

fn hdr_shown() -> hdr::Mode {
    hdr::forced().unwrap_or_else(hdr::next_mode)
}

fn hdr_peak_shown() -> u32 {
    hdr::peak_forced().unwrap_or_else(hdr::next_peak)
}

fn hdr_rows(mode: hdr::Mode) -> &'static [Item] {
    if mode == hdr::Mode::Off {
        &[Item::Hdr]
    } else {
        &[Item::Hdr, Item::HdrPeak, Item::HdrPaper, Item::HdrBlack]
    }
}

fn hdr_paper_shown() -> u32 {
    hdr::paper_forced().unwrap_or_else(hdr::next_paper)
}

fn black_words(units: u32) -> String {
    match units {
        0 => tr("menu.hdr_peak.screen"),
        n => locale::format(&tr("menu.hdr.nits"), &[&(f64::from(n) / f64::from(hdr::BLACK_UNIT)).to_string()]),
    }
}

fn paper_choices(nits: u32) -> Control {
    let words = |n: u32| locale::format(&tr("menu.hdr.nits"), &[&n.to_string()]);
    let mut names: Vec<(String, bool)> = hdr::PAPER_WHITES.iter().map(|&n| (words(n), true)).collect();
    let picked = hdr::PAPER_WHITES.iter().position(|&n| n == nits).unwrap_or_else(|| {
        names.push((words(nits), true));
        names.len() - 1
    });
    Control::Choices { names, picked }
}

fn black_choices(units: u32) -> Control {
    let names = hdr::BLACKS.iter().map(|&n| (black_words(n), true)).collect();
    let picked = hdr::BLACKS.iter().position(|&n| n == units).unwrap_or(0);
    Control::Choices { names, picked }
}

fn paper_lock(forced: Option<u32>) -> Option<String> {
    forced.map(|_| locale::format(&tr("menu.status.forced"), &[hdr::UI_SWITCH]))
}

fn hdr_mode_key(mode: hdr::Mode) -> &'static str {
    match mode {
        hdr::Mode::Auto => "menu.hdr.auto",
        hdr::Mode::On => "on",
        hdr::Mode::Off => "off",
    }
}

fn hdr_choices(mode: hdr::Mode) -> Control {
    let names = hdr::Mode::ALL.iter().map(|&m| (tr(hdr_mode_key(m)), true)).collect();
    Control::Choices { names, picked: mode.index() }
}

fn peak_words(peak: u32, screen: Option<f32>) -> String {
    match (peak, screen) {
        (0, Some(own)) => {
            format!("{} ({})", tr("menu.hdr_peak.screen"), locale::format(&tr("menu.hdr.nits"), &[&nits(own)]))
        }
        (0, None) => tr("menu.hdr_peak.screen"),
        (n, _) => locale::format(&tr("menu.hdr.nits"), &[&n.to_string()]),
    }
}

fn peak_choices(peak: u32, screen: Option<f32>) -> Control {
    let mut names: Vec<(String, bool)> = hdr::PEAKS.iter().map(|&n| (peak_words(n, screen), true)).collect();
    let picked = hdr::PEAKS.iter().position(|&n| n == peak).unwrap_or_else(|| {
        names.push((peak_words(peak, screen), true));
        names.len() - 1
    });
    Control::Choices { names, picked }
}

fn screen_peak(screen: hdr::ScreenHdr) -> Option<f32> {
    match screen {
        hdr::ScreenHdr::On(peak) => Some(peak),
        _ => None,
    }
}

fn hdr_lock(forced: Option<hdr::Mode>) -> Option<String> {
    forced.map(|_| locale::format(&tr("menu.status.forced"), &[hdr::SWITCH]))
}

fn peak_lock(forced: Option<u32>) -> Option<String> {
    forced.map(|_| locale::format(&tr("menu.status.forced"), &[hdr::PEAK_SWITCH]))
}

fn sharpen_label(s: &State) -> String {
    let chosen = s
        .opts
        .iter()
        .position(|o| o.def.key == "upscaler")
        .and_then(|i| wanted(s, i).map(|k| s.opts[i].def.choices[k].text));
    tr(match chosen {
        Some("fsr") => "panel.sharpen.fsr",
        Some("dlss") if sharpen::wanted() == sharpen::Sharpener::Cas => "panel.sharpen.cas",
        Some("dlss") => "panel.sharpen.nis",
        _ => "panel.sharpen",
    })
}

fn title_text(o: &Opt, about: bool) -> String {
    let key = o.def.key;
    if key == "frame_rate" && !kelvaroq_gpu::submission::frame::displayed_cap_enabled() {
        return tr(if about { "panel.help.base_rate" } else { "panel.base_rate" });
    }
    let id = if let Some(i) = PICTURE.iter().position(|k| *k == key || (*k == "vsync" && key == "vsync_interval")) {
        format!("{}.{i}", if about { "panel.help.title" } else { "panel.title_labels" })
    } else {
        format!("title.{key}.{}", if about { "about" } else { "label" })
    };
    if let Some(t) = locale::get(lang::current(), &id) {
        return t.into();
    }
    let key = match key {
        "upscaler" => {
            if about {
                "ui.help.upscaler"
            } else {
                "panel.upscaler"
            }
        }
        "upscaler_mode" => {
            if about {
                "ui.help.scale"
            } else {
                "ui.scale"
            }
        }
        "render_scale" => {
            if about {
                "ui.help.render_scale"
            } else {
                "ui.render_scale"
            }
        }
        "upscaler_sharpening" => {
            if about {
                "ui.help.sharpen"
            } else {
                "panel.sharpen"
            }
        }
        "frame_generation" => {
            if about {
                "ui.help.fg"
            } else {
                "panel.frame_generation"
            }
        }
        "frame_generator" => {
            if about {
                "ui.help.generator"
            } else {
                "ui.generator"
            }
        }
        "reflex" => {
            let row = card::latency_row().unwrap_or(LatencyRow::Reflex);
            if about { row.help_key() } else { row.label_key() }
        }
        "texture_detail" => {
            if about {
                "ui.help.texture"
            } else {
                "ui.texture"
            }
        }
        _ => return if about { o.def.about } else { o.def.label }.into(),
    };
    tr(key)
}

pub(super) fn reason(s: &State, item: Item) -> Option<String> {
    match item {
        Item::AntiLag => {
            use kelvaroq_gpu::presentation::antilag::{self, State};
            antilag::state().filter(|state| state.locked()).map(|state| {
                if state == State::Bypassed {
                    format!("{} (KELVAROQ_ANTILAG2=0)", tr(state.label()))
                } else {
                    tr(state.label())
                }
            })
        }
        Item::Preset if std::env::var_os("KELVAROQ_DLSS_PRESET").is_some() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_DLSS_PRESET"]))
        }
        Item::Preset if card::preview() => None,
        Item::Preset => dlss::unavailable(1).map(str::to_owned),
        Item::Shape if kelvaroq_gpu::device::console::current() == kelvaroq_gpu::device::console::Console::SeriesS => {
            Some(tr("menu.shape.locked_s"))
        }
        Item::Shape if !super::super::pool_can_be_sized() => Some(output_reason()),
        Item::WideUi if !super::super::pool_can_be_sized() => Some(output_reason()),
        Item::WideUi
            if std::env::var("KELVAROQ_WIDE_UI").is_ok_and(|v| {
                kelvaroq_gpu::presentation::display::WideUi::of_word(&v).is_some()
            }) =>
        {
            Some(locale::format(
                &tr("menu.status.forced"),
                &["KELVAROQ_WIDE_UI"],
            ))
        }
        Item::WideUi
            if kelvaroq_gpu::presentation::display::next_shape()
                == kelvaroq_gpu::presentation::display::Shape::Own =>
        {
            Some(tr("menu.wide_ui.locked"))
        }
        Item::Console if super::editor::CONSOLE_FIXED.load(std::sync::atomic::Ordering::Relaxed) => {
            Some(locale::format(&tr("menu.status.forced"), &["--console"]))
        }
        Item::Vram if kelvaroq_gpu::memory::card_budget::budget_fixed() => Some(card::forced_budget()),
        Item::TextureBudget if texture_budget::forced().is_some() => {
            Some(locale::format(&tr("menu.status.forced"), &[texture_budget::ENV]))
        }
        Item::Anisotropy if anisotropy::forced().is_some() => Some(locale::format(
            &tr("menu.status.forced"),
            &[anisotropy::SWITCH],
        )),
        Item::DlssSharpener if sharpen::forced().is_some() => Some(locale::format(
            &tr("menu.status.forced"),
            &[sharpen::SWITCH],
        )),
        Item::DlssSharpener if !sharpening_on(s) => Some(tr("menu.dlss_sharpener.off")),
        Item::AliasShare if std::env::var_os("KELVAROQ_ALIAS_SHARE").is_some() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_ALIAS_SHARE"]))
        }
        Item::DlssFgRoute if fg_route_env().is_some() => Some(locale::format(&tr("menu.status.forced"), &[FG_ROUTE_ENV])),
        Item::XefgMfg if xefg_mfg_env() => Some(locale::format(&tr("menu.status.forced"), &[XEFG_MFG_ENV])),
        Item::Priority | Item::Cores | Item::Ecores | Item::PipelineWorkers | Item::KeepAwake | Item::MfgUnlocker => {
            perf_forced(item).map(|var| locale::format(&tr("menu.status.forced"), &[var]))
        }
        Item::RayTracing
            if matches!(
                kelvaroq_gpu::raytracing::structures::standing(),
                kelvaroq_gpu::raytracing::structures::Standing::BelowTier11(_)
            ) =>
        {
            Some(tr("menu.rt.no_dxr"))
        }
        Item::ScreenEffect(at) => screen_effects::lock(at),
        Item::FgAuto => fg_auto_lock(automatic::forced()),
        Item::CapFrames => cap_frames_lock(kelvaroq_gpu::submission::frame::cap_frames_forced()),
        Item::DlssRr => dlss_rr_lock(rr::forced(), rr::locked()),
        Item::PrepOverlay if kelvaroq_gpu::overlay::prep_override().is_some() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_PREP_OVERLAY"]))
        }
        Item::SimpleBackground | Item::Opacity if !kelvaroq_gpu::overlay::blends() => {
            Some(tr("ui.blend_missing"))
        }
        Item::Tearing => tearing::forced()
            .map(|_| locale::format(&tr("menu.status.forced"), &["KELVAROQ_PRESENT_TEARING"])),
        Item::Hdr => hdr_lock(hdr::forced()),
        Item::HdrPeak => peak_lock(hdr::peak_forced()),
        Item::HdrPaper => paper_lock(hdr::paper_forced()),
        Item::Setting(i) if s.opts[i].def.key == "taa" && dlss::title_aa_in_place_of().is_some() => {
            dlss::title_aa_in_place_of().map(title_aa_words)
        }
        Item::Setting(i) if s.opts[i].def.key == "taa" && kelvaroq_gpu::presentation::upscale::dlss::answers() => {
            Some(tr("menu.taa.required"))
        }
        Item::Setting(i) if s.opts[i].def.key == "taa" && kelvaroq_gpu::presentation::upscale::dlss::answers() => {
            Some(tr("menu.taa.no_effect"))
        }
        Item::Missing(key) => Some(tr(match key {
            "panel.adapter" => "ui.adapter_missing",
            "panel.lod_bias" => "ui.lod_missing",
            "panel.skip_intro" => "ui.intro_missing",
            k if k.starts_with("panel.toggles.") => "ui.pass_missing",
            _ => "ui.unsupported",
        })),
        Item::SoundDevice | Item::SoundVolume | Item::SoundMute | Item::SoundChannels if !audio_endpoint::on() => {
            Some(locale::format(&tr("audio.needs_switch"), &["KELVAROQ_AUDIO_PROXY=1"]))
        }
        Item::SoundLatency if !audio::v2_on() => Some(locale::format(&tr("audio.needs_switch"), &["KELVAROQ_XMA_V2=1"])),
        Item::IgnoreKbm if kbm_ignore::forced().is_some() => Some(locale::format(
            &tr("menu.status.forced"),
            &["KELVAROQ_KBM_IGNORE"],
        )),
        Item::MouseEnabled if crate::modules::input::gameinput::mouse::forced_by_switch() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_MOUSE"]))
        }
        Item::WheelZoom if crate::modules::input::gameinput::mouse::zoom::forced_by_switch() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_WHEEL_ZOOM"]))
        }
        Item::PadTriggers | Item::PadIntensity | Item::PadLight if crate::modules::input::gameinput::pad_effects::off() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_PAD_EFFECTS"]))
        }
        Item::PadHaptics | Item::PadVibration if crate::modules::input::gameinput::haptics_switched_off() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_DUALSENSE_HAPTICS"]))
        }
        Item::Prompts if std::env::var("KELVAROQ_PS_PROMPTS").is_ok_and(|v| v.trim() == "0") => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_PS_PROMPTS"]))
        }
        Item::Dlc | Item::DlcAddon(_) if crate::modules::online::xstore::dlc_forced().is_some() => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_DLC"]))
        }
        Item::DlcAddon(_) if !profile::current().dlc.enabled => Some(tr("menu.dlc.all_off")),
        Item::Bind(_) | Item::ResetKeys | Item::KeyLayout | Item::KeyContext if *profile::KEYS_FIXED => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_KEY_BINDINGS"]))
        }
        Item::PadHeading | Item::PadButton(_) | Item::ResetPad if *profile::PAD_FIXED => {
            Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_PAD_MAP"]))
        }
        Item::Setting(i) => {
            let o = &s.opts[i];
            let maker = (o.def.target == Target::Reflex).then(card::latency_row).flatten();
            if let Some(row) = maker
                && let Some(lock) = card::latency_lock(row)
            {
                return Some(lock);
            }
            if o.def.target == Target::Reflex && maker.is_none() && !card::reflex_visible() {
                return Some(tr("panel.nvidia_only"));
            }
            if let Some(var) = o.def.env.filter(|_| o.env.is_some()) {
                return Some(locale::format(&tr("menu.status.forced"), &[var]));
            }
            if o.def.target.writes_guest_block() && s.manager.is_none() && !super::super::quality_held(o.def.key) {
                return Some(tr("panel.title_missing"));
            }
            if o.def.about.contains("no reader") {
                return Some(tr("ui.no_reader"));
            }
            match o.def.target {
                Target::FrameGeneration | Target::FrameGenerator if !frame_generation_offered() => {
                    none_offered().or_else(|| dlssfg::offered().err())
                }
                Target::Upscaler | Target::UpscalerScale | Target::RenderScale | Target::Sharpening
                    if !card::preview() && dlss::not_offered(1).is_some() && dlss::not_offered(2).is_some()
                        && (!*kelvaroq_gpu::overlay::adapter::ENABLED || dlss::not_offered(3).is_some()) =>
                {
                    dlss::not_offered(1).map(str::to_owned)
                }
                Target::Reflex if maker.is_some() => None,
                Target::Reflex => reflex::unavailable().map(str::to_owned),
                Target::CrowdDensity if !population::available(population::Group::Crowd) => {
                    Some(tr("menu.world.unavailable"))
                }
                Target::TrafficDensity if !population::available(population::Group::Traffic) => {
                    Some(tr("menu.world.unavailable"))
                }
                Target::DrawDistance if !super::super::draw_distance_live(s) => Some(tr("menu.world.unavailable")),
                Target::OutputSize { .. } if super::super::screen_given() => {
                    Some(locale::format(&tr("resolution.screen"), &[&tr("panel.aspects.3")]))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

pub(super) fn untested_reason() -> String {
    locale::format(&tr("resolution.untested"), &[kelvaroq_gpu::device::console::current().name()])
}

fn output_reason() -> String {
    locale::format(&tr("resolution.unavailable"), &[kelvaroq_gpu::device::console::current().name()])
}

fn output_locked(o: &Opt, over: &[usize]) -> Option<String> {
    let sizes: Vec<&str> = over.iter().filter_map(|&k| o.def.choices.get(k)).map(|c| c.text).collect();
    (!sizes.is_empty()).then(|| {
        locale::format(&tr("resolution.locked"), &[kelvaroq_gpu::device::console::current().name(), &sizes.join(" · ")])
    })
}

fn multiplier_reason(v: u32) -> Option<String> {
    if kelvaroq_gpu::presentation::framegen::xefg::asked() {
        let most = kelvaroq_gpu::presentation::framegen::xefg::offered().unwrap_or(1);
        if v <= most {
            return None;
        }
        let limit = locale::format(&tr("fg.limit_most"), &["XeSS", &format!("\u{d7}{}", most + 1)]);
        let why = match xefg_mfg::outcome() {
            Some(o) if o.reason_id == "not_offered" => Some(no_xess_mfg_words(unlocker::family())),
            Some(o) if o.reason_id == "off_by_player" => {
                Some(locale::format(&tr("fg.route.turn_on"), &[&tr("menu.xefg_mfg")]))
            }
            Some(o) if o.state() == "refused" => Some(tr("fg.xefg.refused")),
            Some(o) if o.unlocked && most < xefg_mfg::MOST_GENERATED => Some(tr("fg.xefg.fewer")),
            _ => None,
        };
        return Some(match why {
            Some(why) => format!("{limit} {why}"),
            None => limit,
        });
    }
    let (generator, _) = match dlssfg::offered() {
        Ok(found) => found,
        Err(_) if unlocker::route_taken() && dlssfg::offered_by(dlssfg::Generator::Dlss).is_ok() => {
            return Some(tr("fg.route.fsr_off"));
        }
        Err(_) if unlocker::route_state() == RouteState::Failed && dlssfg::offered_by(dlssfg::Generator::Fsr).is_ok() => {
            return Some(tr("fg.route.failed"));
        }
        Err(reason) => return Some(none_offered().unwrap_or(reason)),
    };
    let m = Multiplier::of_generated(v)?;
    match offer::accepts(generator, m) {
        Ok(()) => None,
        Err(offer::Refusal::Missing(reason)) if generator == dlssfg::Generator::Dlss => Some(dlss_missing(reason)),
        Err(offer::Refusal::Missing(reason)) => Some(reason),
        Err(offer::Refusal::Beyond { most }) => {
            if generator == dlssfg::Generator::Dlss
                && let Some(hint) = mfg_driver::Limit::current().reason(v, most)
            {
                return Some(hint);
            }
            Some(locale::format(&tr("fg.limit_most"), &[generator.name(), &format!("\u{d7}{}", most + 1)]))
        }
        Err(offer::Refusal::DynamicNeedsMore) => Some(tr("fg.dynamic_needs")),
        Err(offer::Refusal::DynamicNotUnlocked) => Some(tr("fg.dynamic_unlocker")),
    }
}

const XEFG_MFG_ENV: &str = "KELVAROQ_XEFG_MFG";

fn xefg_mfg_env() -> bool {
    std::env::var(XEFG_MFG_ENV).is_ok_and(|word| {
        matches!(word.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no" | "1" | "on" | "true" | "yes")
    })
}

fn no_xess_mfg_words(family: &str) -> String {
    let mut said = tr("fg.xefg.no_mfg_model");
    let hint = match family {
        "rtx20" | "rtx30" => Some("fg.xefg.try_dlss_route"),
        "rtx40" | "rtx50" => Some("fg.xefg.try_dlss"),
        _ => None,
    };
    if let Some(key) = hint {
        said.push(' ');
        said.push_str(&tr(key));
    }
    said
}

fn xefg_mfg_shown() -> bool {
    if !xefg_mfg::offered_to_players() && !xefg_mfg_env() {
        return false;
    }
    if let Some(tier) = card::tier() {
        return xefg_mfg_row_shown(tier.word()) && kelvaroq_gpu::presentation::framegen::xefg::unavailable().is_none();
    }
    xefg_mfg_row_shown(unlocker::family())
}

fn xefg_mfg_row_shown(family: &str) -> bool {
    family != "intel"
}

fn xefg_mfg_applies(picked: bool) -> bool {
    xefg_mfg_applies_of(picked, kelvaroq_gpu::presentation::framegen::xefg::asked(), xefg_row_any())
}

fn xefg_mfg_applies_of(picked: bool, in_force: bool, any: bool) -> bool {
    any || picked || in_force
}

fn xefg_row_any() -> bool {
    static ANY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANY.get_or_init(|| std::env::var("KELVAROQ_XEFG_ROW_ANY").is_ok_and(|v| v.trim() == "1"))
}

const MFG_UNLOCKER_ENV: &str = "KELVAROQ_MFG_UNLOCKER";

fn mfg_unlocker_env_of(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(false),
        "force" => Some(true),
        _ => None,
    }
}

fn mfg_unlocker_env() -> Option<bool> {
    mfg_unlocker_env_of(std::env::var(MFG_UNLOCKER_ENV).ok().as_deref())
}

fn perf_forced(item: Item) -> Option<&'static str> {
    use crate::modules::system::{lifecycle::awake, placement, priority};
    let (fixed, var) = match item {
        Item::Priority => (priority::forced().is_some(), priority::SWITCH),
        Item::Cores => (placement::forced().is_some(), "KELVAROQ_CORES"),
        Item::Ecores => (kelvaroq_gpu::platform::processors::background_forced().is_some(), "KELVAROQ_ECORE_BACKGROUND"),
        Item::PipelineWorkers => (kelvaroq_gpu::pipeline::workers_forced().is_some(), "KELVAROQ_PIPELINE_WORKERS"),
        Item::KeepAwake => (awake::forced().is_some(), "KELVAROQ_KEEP_AWAKE"),
        Item::MfgUnlocker => (mfg_unlocker_env().is_some(), MFG_UNLOCKER_ENV),
        _ => return None,
    };
    fixed.then_some(var)
}

fn perf_key(item: Item) -> &'static str {
    match item {
        Item::Priority => "menu.priority",
        Item::Cores => "menu.cores",
        Item::Ecores => "menu.ecores",
        Item::PipelineWorkers => "menu.pipeline_workers",
        Item::KeepAwake => "menu.keep_awake",
        _ => "menu.mfg_unlocker",
    }
}

fn perf_choices(s: &State, item: Item) -> Option<(Vec<String>, usize)> {
    use super::editor::WORKERS;
    use crate::modules::system::{lifecycle::awake, placement::PlacementMode, priority};
    use kelvaroq_gpu::platform::processors::{Background, background_forced};
    let l = s.menu.launch.unwrap_or_else(super::editor::startup);
    let (mut names, file) = match item {
        Item::Priority => (vec![tr("menu.priority.normal"), tr("menu.priority.above_normal")], priority::setting().index()),
        Item::Cores => (vec![tr("menu.cores.fast"), tr("menu.cores.title"), tr("menu.cores.free")], l.placement),
        Item::Ecores => (vec![tr("menu.ecores.pipelines"), tr("menu.ecores.all"), tr("off")], l.ecores),
        Item::PipelineWorkers => (
            WORKERS.iter().map(|&n| if n == 0 { tr("menu.pipeline_workers.auto") } else { n.to_string() }).collect(),
            l.workers,
        ),
        Item::KeepAwake => (vec![tr("off"), tr("on")], usize::from(!l.keep_awake_off)),
        Item::MfgUnlocker => (vec![tr("off"), tr("on")], usize::from(!l.mfg_unlocker_off)),
        _ => return None,
    };
    let shown = match item {
        Item::Priority => priority::forced().map_or(file, priority::Priority::index),
        Item::Cores => crate::modules::system::placement::forced().map_or(file, PlacementMode::index),
        Item::Ecores => background_forced().map_or(file, Background::index),
        Item::PipelineWorkers => match kelvaroq_gpu::pipeline::workers_forced() {
            None => file,
            Some(n) => WORKERS.iter().position(|&w| w == n as u64).unwrap_or_else(|| {
                names.push(n.to_string());
                names.len() - 1
            }),
        },
        Item::KeepAwake => awake::forced().map_or(file, usize::from),
        _ => mfg_unlocker_env().map_or(file, usize::from),
    };
    Some((names, shown))
}

pub(super) fn stepped_over(s: &State, o: &Opt, over: &[usize]) -> Option<String> {
    if matches!(o.def.target, Target::OutputSize { .. }) {
        return output_locked(o, over);
    }
    if o.def.target != Target::FrameGeneration || over.is_empty() {
        return None;
    }
    let said = mfg_driver::locked(s, o, over.iter().copied(), |label, why| format!("{label}: {why}"));
    (!said.is_empty()).then(|| locale::format(&tr("fg.locked"), &[&said.join(" · ")]))
}

fn multiplier_text(text: &str) -> String {
    if text == "dynamic" { tr("fg.dynamic") } else { multiplier_word(text).unwrap_or_else(|| text.to_owned()) }
}

pub(super) fn multiplier_word(text: &str) -> Option<String> {
    let n = text.strip_suffix('x')?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| format!("\u{d7}{n}"))
}

fn multiplier_status(s: &State, o: &Opt) -> String {
    let mut parts = Vec::new();
    if let Some(applied) = dlssfg::applied() {
        parts.push(applied_words(&applied));
    }
    let locked = mfg_driver::locked(s, o, 0..o.def.choices.len(), |label, why| format!("{label} ({why})"));
    if !locked.is_empty() {
        parts.push(locale::format(&tr("fg.locked"), &[&locked.join(" · ")]));
    }
    if let Some(reasons) = multiplier_warning(o) {
        parts.push(locale::format(&tr("fg.warning.because"), &[&reasons.join(", ")]));
    }
    if unlocker::lifts(dlssfg::ngx_most().max(1)) {
        parts.push(format!("{}. {}", tr("fg.unlocker"), tr("fg.unlocker_hint")));
    }
    if let Some(line) = route_run_text() {
        parts.push(line);
    }
    let picked = o.wanted.and_then(|k| o.def.choices.get(k)).is_some_and(|c| c.value > 0.0);
    if picked
        && dlss::own_asked()
        && (dlss::for_frame_generation() || dlss::asks_for_frame_generation() || dlss::native_at_start())
    {
        parts.push(tr("fg.native_quality"));
    }
    parts.join("  ")
}

fn applied_words(a: &dlssfg::Applied) -> String {
    let name = a.generator.name();
    let mut said = vec![locale::format(&tr("fg.truth.applied"), &[&format!("\u{d7}{}", a.set + 1)])];
    if let Some(c) = a.confirmed {
        said.push(locale::format(&tr("fg.truth.confirmed"), &[&choice_label(&format!("{c:.1}"))]));
    }
    match applied_shortfall(a) {
        Some(Shortfall::Refused) => said.push(locale::format(
            &tr("fg.truth.refused"),
            &[name, &format!("\u{d7}{}", a.asked.min(a.most) + 1)],
        )),
        Some(Shortfall::Fewer) => said.push(locale::format(&tr("fg.truth.fewer"), &[name])),
        None => {}
    }
    said.join(" ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortfall {
    Refused,
    Fewer,
}

fn applied_shortfall(a: &dlssfg::Applied) -> Option<Shortfall> {
    if a.set < a.asked.min(a.most) {
        return Some(Shortfall::Refused);
    }
    a.confirmed.filter(|&c| c + 0.5 < a.set as f32).map(|_| Shortfall::Fewer)
}

fn multiplier_warning(o: &Opt) -> Option<Vec<String>> {
    let v = o.def.choices.get(o.wanted?)?.value as u32;
    let m = Multiplier::of_generated(v)?;
    let (generator, _) = dlssfg::offered().ok()?;
    let found = offer::warnings(generator, m);
    if found.is_empty() {
        return None;
    }
    let base = offer::base_rate().and_then(|b| b.judged()).map_or_else(String::new, |fps| format!("{fps:.0}"));
    Some(
        found
            .into_iter()
            .map(|w| match w {
                offer::Warning::LowBaseRate => locale::format(&tr("fg.warning.low_base"), &[&base]),
                offer::Warning::CardTier => tr("fg.warning.tier"),
                offer::Warning::VideoMemory => tr("fg.warning.vram"),
            })
            .collect(),
    )
}

pub(super) fn choice_reason(s: &State, o: &Opt, index: usize) -> Option<String> {
    let value = o.def.choices.get(index)?.value;
    let v = value as u32;
    match o.def.target {
        Target::Reflex if v == 2 && card::latency_row().is_some_and(|row| !row.boost()) => {
            Some(tr("menu.latency.no_boost"))
        }
        Target::OutputSize { .. } if !super::super::output_starts(value) => Some(output_reason()),
        Target::OutputSize { .. } => {
            let (w, h) = kelvaroq_game::settings::unpack_size(value);
            let series_s = kelvaroq_gpu::device::console::current() == kelvaroq_gpu::device::console::Console::SeriesS;
            (!kelvaroq_game::output::verified(series_s, [w, h])).then(untested_reason)
        }
        #[cfg(test)]
        Target::Upscaler if card::preview() => if v == 1 { card::dlss_lock() } else { None },
        #[cfg(test)]
        Target::FrameGenerator if card::preview() => if v == 1 { card::generator_lock() } else { None },
        Target::Upscaler if v == 1 => card::dlss_lock().or_else(|| dlss::not_offered(v).map(str::to_owned)),
        Target::Upscaler if v != 0 => dlss::not_offered(v).map(str::to_owned),
        Target::UpscalerScale if value > f64::from(dlss::most_scale()) + 1e-6 => {
            let [w, h] = dlss::output_size();
            let (rw, rh) = dlss::render_size_for(w as i32, h as i32, 1.0);
            Some(locale::format(&tr("upscaler.dlaa_held"), &[&format!("{rw}\u{d7}{rh}")]))
        }
        Target::RenderScale if value > f64::from(dlss::most_scale()) + 1e-6 => Some(locale::format(
            &tr("upscaler.scale_held"),
            &[&format!("{:.0}%", f64::from(dlss::most_scale()) * 100.0)],
        )),
        Target::FrameGenerator if v == 1 && card::tier().is_some() => card::generator_lock().or_else(|| {
            if dlss::native_at_start() { None } else { dlssfg::offered_by(dlssfg::Generator::Dlss).err().map(dlss_missing) }
        }),
        Target::FrameGeneration if card::preview() || dlss::native_at_start() => card::unprobed_multiplier(s, v),
        Target::FrameGenerator if dlss::native_at_start() => None,
        Target::FrameGenerator if v == 1 => dlssfg::offered_by(dlssfg::Generator::Dlss).err().map(dlss_missing),
        Target::FrameGenerator if v == 3 => kelvaroq_gpu::presentation::framegen::xefg::unavailable().map(str::to_owned),
        Target::FrameGenerator => dlssfg::offered_by(dlssfg::Generator::Fsr)
            .err()
            .map(|own| generator_reason(dlssfg::Generator::Fsr).unwrap_or(own)),
        Target::FrameGeneration if v > 0 => multiplier_reason(v),
        _ => None,
    }
}

pub(in crate::settings) const SLIDERS: [&str; 27] = [
    "render_scale",
    "upscaler_sharpening",
    "draw_distance",
    "crowd_density",
    "traffic_density",
    "gamma",
    "motion_blur_limit",
    "motion_blur_scale",
    "lod_scale",
    "grass_lod",
    "tex_lod_scale_global",
    "tex_lod_scale_mat_high",
    "tex_lod_scale_mat_med",
    "tex_lod_scale_mat_low",
    "tex_lod_scale_buildings",
    "tex_lod_scale_objects",
    "tex_lod_scale_hd",
    "tex_lod_scale_orphan_hd",
    "tex_lod_scale_lod",
    "tex_lod_scale_slod1",
    "tex_lod_scale_slod2",
    "tex_lod_scale_slod3",
    "tex_lod_scale_slod4",
    "small_cull_threshold",
    "sharpen_intensity",
    "vehicle_lod_bias",
    "manual_mip_bias",
];

pub(super) fn slider(o: &Opt) -> bool {
    SLIDERS.contains(&o.def.key)
}

pub(super) fn parts_only(o: &Opt) -> bool {
    o.def.target == Target::RenderScale
}

pub(super) fn slider_at(o: &Opt) -> usize {
    o.wanted
        .or_else(|| o.def.choices.iter().position(|c| Some(c.text) == o.def.target.describe_engine_default()))
        .or_else(|| {
            let own = o.title?;
            (0..o.def.choices.len()).min_by(|&a, &b| {
                (o.def.choices[a].value - own).abs().total_cmp(&(o.def.choices[b].value - own).abs())
            })
        })
        .unwrap_or(0)
}

fn part_text(o: &Opt) -> String {
    let c = &o.def.choices[slider_at(o)];
    let [w, h] = dlss::output_size();
    let (rw, rh) = dlss::render_size_for(w as i32, h as i32, c.value as f32);
    part_words(c.text, [rw, rh], [w as i32, h as i32])
}

fn part_words(part: &str, render: [i32; 2], output: [i32; 2]) -> String {
    format!("{part} \u{b7} {}\u{d7}{} \u{2192} {}\u{d7}{}", render[0], render[1], output[0], output[1])
}

pub(super) struct Detail {
    pub line: Line,
    pub help: String,
    pub status: String,
    pub later: bool,
}
pub(super) fn detail(s: &State, item: Item) -> Detail {
    with_held(s, item, detail_in_force(s, item))
}

fn detail_in_force(s: &State, item: Item) -> Detail {
    if let Item::Heading(page) = item {
        let line = Line { label: tr(TABS[page]), badge: String::new(), control: Control::Section, value: String::new(), enabled: true };
        return Detail { line, help: String::new(), status: String::new(), later: false };
    }
    if let Item::Kicker(key) = item {
        let line = Line { label: tr(key), badge: String::new(), control: Control::Section, value: String::new(), enabled: true };
        return Detail { line, help: String::new(), status: String::new(), later: false };
    }
    let p = profile::current();
    let mut status = tr("menu.status.live");
    let mut later = false;
    let mut pending = false;
    let mut hdr_now = None;
    let (label, value, help) = match item {
        Item::Setting(i) => {
            let o = &view(s, i);
            match o.when(s.live) {
                TakesEffect::Start(_) => {
                    later = true;
                    pending = o.wanted != o.running;
                    status = tr(if pending {
                        "menu.status.pending"
                    } else {
                        "menu.status.next"
                    });
                }
                TakesEffect::Reset => status = tr("ui.reset_frame"),
                TakesEffect::Now => {
                    if let Some(series) = rate_series(o) {
                        status = format!("{status} \u{b7} {series}");
                    }
                }
            }
            if o.def.target == Target::Reflex
                && let Some(row) = card::latency_row()
                && card::latency_waits(row)
            {
                later = true;
                let next = s.menu.launch.unwrap_or_else(super::editor::startup).vendor_latency;
                pending = next != super::editor::startup().vendor_latency;
                status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            }
            let value = if let Target::OutputSize { .. } = o.def.target
                && let Some([w, h]) = kelvaroq_gpu::presentation::display::chosen_size()
            {
                format!("{w}x{h}")
            } else if let Some((v, _)) = &o.env {
                v.clone()
            } else if parts_only(o) {
                part_text(o)
            } else if o.def.target == Target::UpscalerScale && super::scale::selected(s, i) == super::list::Entry::UltraQuality {
                tr("choice.ultra_quality")
            } else if o.def.key == "taa"
                && kelvaroq_gpu::presentation::upscale::reset::title_aa_guard()
                && let Some(requested) = o.wanted.map(|k| o.def.choices[k].value).or(o.title)
            {
                let effective = super::super::held_for_upscaler(o.def, requested);
                let mut label = o.number(requested);
                if requested != effective {
                    label = format!("{label} \u{2192} {}", o.number(effective));
                }
                if o.wanted.is_none() {
                    label = format!("{} \u{b7} {label}", tr("panel.title_own"));
                }
                label
            } else if let Some(k) = o.wanted {
                let held = super::super::held_for_upscaler(o.def, o.def.choices[k].value);
                let k = o.def.choices.iter().position(|c| c.value == held).unwrap_or(k);
                with_render_size(o.def.key, choice_words(s, o.def.key, o.def.choices[k].text), o.def.choices[k].text)
            } else if let Target::OutputSize { .. } = o.def.target
                && let Some([w, h]) = kelvaroq_gpu::presentation::display::title_output()
            {
                format!("{} \u{b7} {w}x{h}", tr("menu.hint.default"))
            } else if slider(o)
                && let Some(own) = o.def.target.describe_engine_default()
            {
                format!("{} \u{b7} {}", tr("menu.hint.default"), choice_words(s, o.def.key, own))
            } else if let Some(v) = o.title {
                let own = o.def.choices.iter().find(|c| c.value == v).map_or("", |c| c.text);
                with_render_size(o.def.key, format!("{} · {}", tr("panel.title_own"), o.number(v)), own)
            } else {
                tr("menu.hint.default")
            };
            let mut help = title_text(o, true);
            if let Some(why) = card::choice_note(o) {
                help = format!("DLSS · {why}. {help}");
            }
            if o.def.key == "upscaler_mode" && kelvaroq_gpu::presentation::upscale::dlss::answers() {
                help.push(' ');
                help.push_str(&render_modes());
            }
            let label = if o.def.key == "upscaler_sharpening" { sharpen_label(s) } else { title_text(o, false) };
            (label, value, help)
        }
        Item::Preset | Item::Vram => {
            use super::editor;
            let l = s.menu.launch.unwrap_or_else(editor::startup);
            let start = editor::startup();
            let preset = item == Item::Preset;
            later = true;
            pending = if preset { l.preset != start.preset } else { l.limit != start.limit };
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            if preset {
                let mut help = tr("panel.help.dlss_preset");
                let table = matches!(editor::PRESETS[l.preset], "default" | "recommended");
                if table
                    && let Some(expected) = kelvaroq_gpu::presentation::upscale::dlss::expected_default_preset()
                {
                    help.push(' ');
                    help.push_str(&locale::format(&tr("panel.help.dlss_preset_expected"), &[&expected.to_string()]));
                }
                (
                    tr("panel.dlss_preset"),
                    match editor::PRESETS[l.preset] {
                        "default" => tr("menu.hint.default"),
                        "recommended" => tr("menu.dlss_preset.recommended"),
                        letter => letter.to_uppercase(),
                    },
                    help,
                )
            } else if *kelvaroq_gpu::memory::card_budget::limits::WIDE {
                card::applied_memory_row(l.limit, pending)
            } else if *kelvaroq_gpu::overlay::adapter::ENABLED {
                card::memory_row(l.limit)
            } else {
                (
                    tr("panel.vram_limit"),
                    if l.limit == 0 {
                        tr("menu.hint.default")
                    } else {
                        gigabytes(l.limit)
                    },
                    tr("panel.help.vram_limit"),
                )
            }
        }
        Item::TextureBudget => {
            let mode = texture_budget::forced().unwrap_or_else(|| s.menu.launch.unwrap_or_else(super::editor::startup).texture_budget);
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            (tr("panel.texture_budget"), tr(&format!("texture_budget.{}", mode.word())), tr("panel.help.texture_budget"))
        }
        Item::Anisotropy => {
            let at = anisotropy::wanted().index();
            let shown = anisotropy_names().into_iter().nth(at).unwrap_or_default();
            (tr("menu.anisotropy"), shown, tr("menu.anisotropy.help"))
        }
        Item::DlssSharpener => {
            let shown = sharpener_names()
                .into_iter()
                .nth(sharpen::wanted().index())
                .unwrap_or_default();
            (
                tr("menu.dlss_sharpener"),
                shown,
                tr("menu.dlss_sharpener.help"),
            )
        }
        Item::AliasShare => {
            use super::editor;
            let l = s.menu.launch.unwrap_or_else(editor::startup);
            later = true;
            pending = l.alias_share != editor::startup().alias_share;
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            (
                tr("panel.alias_share"),
                tr(&format!("panel.alias_shares.{}", l.alias_share)),
                tr("panel.help.alias_share"),
            )
        }
        Item::DlssFgRoute => {
            use super::editor;
            let on = s.menu.launch.unwrap_or_else(editor::startup).fg_route;
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            (tr("menu.dlss_fg_route"), tr(if on { "on" } else { "off" }), tr("menu.dlss_fg_route.help"))
        }
        Item::XefgMfg => {
            use super::editor;
            let on = !s.menu.launch.unwrap_or_else(editor::startup).xefg_mfg_off;
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            (tr("menu.xefg_mfg"), tr(if on { "on" } else { "off" }), tr("menu.xefg_mfg.help"))
        }
        Item::RayTracing => {
            use super::editor;
            use kelvaroq_gpu::raytracing::structures::{Standing, standing};
            let on = !s.menu.launch.unwrap_or_else(editor::startup).rt_off;
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            let mut help = tr("menu.rt.help");
            let running = standing();
            if running == Standing::SetupFailed {
                help.push(' ');
                help.push_str(&tr("menu.rt.failed"));
            }
            let note = std::env::var("KELVAROQ_RT_OFF_NOTE").ok();
            if rt_off_note(on, running, note.as_deref()) {
                help.push(' ');
                help.push_str(&tr("menu.rt.off_note"));
            }
            (tr("menu.rt"), tr(if on { "on" } else { "off" }), help)
        }
        Item::RtOffLight => {
            let off = s
                .menu
                .launch
                .unwrap_or_else(super::editor::startup)
                .light_off;
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending {
                "menu.status.pending"
            } else {
                "menu.status.next"
            });
            (
                tr("menu.rt_off_light"),
                tr(if off { "off" } else { "rt_off_light.uniform" }),
                tr("menu.rt_off_light.help"),
            )
        }
        Item::ScreenEffect(at) => {
            if !super::super::effects::live_row(usize::from(at)) {
                later = true;
                pending = waits_for_launch(s, item);
                status = tr(if pending {
                    "menu.status.pending"
                } else {
                    "menu.status.next"
                });
            }
            screen_effects::words(s, at)
        }
        Item::Priority | Item::Cores | Item::Ecores | Item::PipelineWorkers | Item::KeepAwake | Item::MfgUnlocker => {
            let (names, shown) = perf_choices(s, item).unwrap_or_default();
            if item != Item::Priority {
                later = true;
                pending = waits_for_launch(s, item);
                status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            }
            let key = perf_key(item);
            (tr(key), names.get(shown).cloned().unwrap_or_default(), tr(&format!("{key}.help")))
        }
        Item::Dlc | Item::DlcAddon(_) => {
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            match item {
                Item::DlcAddon(i) => {
                    let name = super::super::addons::FREE.get(usize::from(i)).map_or("", |a| a.name);
                    (tr(&format!("menu.dlc.{name}")), tr(if dlc_on(&p, i) { "on" } else { "off" }), String::new())
                }
                _ => (tr("menu.dlc.all"), tr(if p.dlc.enabled { "on" } else { "off" }), tr("menu.dlc.help")),
            }
        }
        Item::Console => {
            use super::editor;
            let file = s.menu.launch.unwrap_or_else(editor::startup).console;
            let name = match file {
                1 => tr("panel.consoles.0"),
                2 => tr("panel.consoles.1"),
                _ => tr("menu.hint.default"),
            };
            later = true;
            pending = file != editor::startup().console;
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            let current = kelvaroq_gpu::device::console::current();
            if kelvaroq_gpu::overlay::perf::unified_metrics() {
                let active = tr(
                    if current == kelvaroq_gpu::device::console::Console::SeriesS {
                        "panel.consoles.1"
                    } else {
                        "panel.consoles.0"
                    },
                );
                status = locale::format(&tr("menu.console_active"), &[&active]);
            } else {
                status += " · ";
                status += current.name();
            }
            let label = if kelvaroq_gpu::overlay::perf::unified_metrics() {
                "menu.console_next"
            } else {
                "panel.console"
            };
            let help = if kelvaroq_gpu::overlay::perf::unified_metrics() {
                "menu.console_help"
            } else {
                "panel.help.console"
            };
            (tr(label), name, tr(help))
        }
        Item::Missing(k) => (tr(k), tr("menu.badge.missing"), String::new()),
        Item::Unavailable(n) => (
            format!("{} ({n})", tr("menu.unavailable_group")),
            String::from(if unavailable_open(s.menu.page) { "-" } else { "+" }),
            String::new(),
        ),
        Item::Display => (
            tr("panel.display"),
            tr(if kelvaroq_gpu::overlay::fullscreen() {
                "panel.fullscreen"
            } else {
                "panel.windowed"
            }),
            tr("panel.help.display"),
        ),
        Item::Aspect => (
            tr("panel.aspect"),
            tr(&format!("panel.aspects.{}", kelvaroq_gpu::presentation::display::aspect().index())),
            tr("panel.help.aspect"),
        ),
        Item::Tearing => {
            later = true;
            let allowed = tearing::next();
            pending = allowed != tearing::current();
            status = tr(if pending {
                "menu.status.pending"
            } else {
                "menu.status.next"
            });
            (
                tr("menu.tearing"),
                tr(if allowed { "on" } else { "off" }),
                tr("menu.tearing.help"),
            )
        }
        Item::Shape => {
            use kelvaroq_gpu::presentation::display;
            later = true;
            pending = display::next_shape() != display::shape();
            status = shape_status(s, display::next_shape());
            (tr("menu.shape"), tr(shape_key(display::next_shape())), tr("menu.shape.help"))
        }
        Item::WideUi => {
            use kelvaroq_gpu::presentation::display;
            later = true;
            pending = display::next_wide_ui() != display::wide_ui();
            (
                tr("menu.wide_ui"),
                tr(wide_ui_key(display::next_wide_ui())),
                tr("menu.wide_ui.help"),
            )
        }
        Item::Perf => {
            if let Some(rates) = perf::panel_rates() {
                status = rates;
            }
            (
                tr("ui.show_perf"),
                tr(if perf::visible() { "on" } else { "off" }),
                tr("ui.perf"),
            )
        }
        Item::SimpleTopCenter => (
            tr("panel.simple_top_center"),
            tr(if p.simple_top_center { "on" } else { "off" }),
            tr("panel.help.simple_top_center"),
        ),
        Item::Corner => (
            tr("panel.position"),
            tr(&format!("panel.corners.{}", p.corner)),
            tr("panel.help.corner"),
        ),
        Item::View => (
            tr("panel.adv.view"),
            tr(if p.advanced {
                "panel.adv.views.1"
            } else {
                "panel.adv.views.0"
            }),
            tr(if p.simple_close && !p.advanced {
                "panel.help.direct_cycle"
            } else {
                "panel.adv.help_view"
            }),
        ),
        Item::SimpleClose => (
            tr("panel.simple_close"),
            tr(if p.simple_close { "on" } else { "off" }),
            tr("panel.help.simple_close"),
        ),
        Item::SimpleBackground => (
            tr("panel.simple_background"),
            tr(if p.simple_background { "on" } else { "off" }),
            tr("panel.help.simple_background"),
        ),
        Item::Opacity => (
            tr("panel.opacity"),
            format!("{}%", p.opacity),
            if *profile::SIMPLE_BACKGROUND {
                tr("panel.help.opacity")
            } else {
                String::new()
            },
        ),
        Item::PanelScale => (tr("panel.scale"), factor(p.scale), tr("panel.help.scale")),
        Item::Section(n) => (
            tr(&format!("panel.sections.{n}")),
            tr(if p.hidden & (1 << n) == 0 { "on" } else { "off" }),
            tr(if perf::unified_metrics() {
                "menu.compact_help"
            } else {
                "panel.help.sections"
            }),
        ),
        Item::Recommended => (tr("panel.recommended"), String::new(), tr("panel.help.recommended")),
        Item::Restart => (
            tr("menu.restart"),
            if s.menu.restart_armed() { tr("menu.restart.again") } else { String::new() },
            tr("menu.restart.help"),
        ),
        Item::Reset => (tr("panel.reset"), String::new(), tr("panel.help.reset")),
        Item::CycleKey => (
            tr("panel.cycle_key"),
            bindings::key_label(p.cycle_key),
            tr(if p.simple_close && !p.advanced {
                "panel.help.direct_cycle"
            } else {
                "panel.help.cycle_key"
            }),
        ),
        Item::Hotkey => (tr("panel.key"), bindings::key_label(p.hotkey), tr("panel.help.key")),
        Item::PrepOverlay => (
            tr("panel.prep_overlay"),
            tr(if kelvaroq_gpu::overlay::prep_override().unwrap_or(p.prep_fullscreen) {
                "panel.prep_overlay.fullscreen"
            } else {
                "panel.prep_overlay.badge"
            }),
            tr("panel.help.prep_overlay"),
        ),
        Item::ShaderBadge => (
            tr("panel.shader_badge"),
            tr(if p.shader_badge { "on" } else { "off" }),
            tr("panel.help.shader_badge"),
        ),
        Item::BenchSize => (
            tr("panel.bench_size"),
            tr(&format!("panel.bench_sizes.{}", usize::from(p.bench_full))),
            tr("panel.help.bench_size"),
        ),
        Item::BenchPlace => (tr("panel.bench_position"), tr(&bench_place_key(p.bench_place)), tr("panel.help.bench_position")),
        Item::Measure => (
            tr("menu.measure"),
            tr(if kelvaroq_gpu::diag::session::measuring() { "on" } else { "off" }),
            tr("menu.measure.help"),
        ),
        Item::CapFrames => (
            tr("menu.cap_frames"),
            tr(CAP_FRAMES_WORDS[usize::from(!cap_frames_displayed())]),
            tr("menu.cap_frames.help"),
        ),
        Item::FgAuto => {
            if let Some(base) = fg_suspended_at() {
                status = fg_suspended_status(automatic::suspension_of(automatic::report().reason), base);
            }
            (tr("menu.fg_auto"), tr(if automatic::on() { "on" } else { "off" }), tr("menu.fg_auto.help"))
        }
        Item::DlssRr => {
            if let Some(text) = dlss_rr_status(&rr::report()) {
                status = text;
            }
            (tr("menu.dlss_rr"), tr(if dlss_rr_on() { "on" } else { "off" }), tr("menu.dlss_rr.help"))
        }
        Item::AntiLag => {
            use kelvaroq_gpu::presentation::antilag;
            let state = antilag::state();
            if !card::preview() && antilag::reporting() && let Some(now) = state.filter(|s| !s.locked()) {
                status = format!("SDK · {}", tr(now.label()));
            }
            let checked = antilag::asked() && !state.is_some_and(|s| s.locked());
            (
                tr("menu.antilag"),
                tr(if checked { "on" } else { "off" }),
                tr("menu.antilag.help"),
            )
        }
        Item::FrameWarp => {
            if let Some(now) = frame_warp_status(framewarp::standing()) {
                status = now;
            }
            (
                tr("menu.frame_warp"),
                tr(if framewarp::setting() { "on" } else { "off" }),
                tr("menu.frame_warp.help"),
            )
        }
        Item::FrameWarpReach => (
            tr("menu.frame_warp_reach"),
            degrees(framewarp::reach()),
            tr("menu.frame_warp_reach.help"),
        ),
        Item::FrameWarpEdges => (
            tr("menu.frame_warp_edges"),
            edges_name(framewarp::edges()),
            tr("menu.frame_warp_edges.help"),
        ),
        Item::Bind(a) => {
            let names = p.layout(s.menu.key_context).keys(a).map(|k| if k == 0 { "—".into() } else { bindings::key_label(k) });
            let slot = s.menu.slot;
            (
                bind_label(a.name()),
                format!(
                    "{}{}   {}{}",
                    if slot == 0 { "› " } else { "" },
                    names[0],
                    if slot == 1 { "› " } else { "" },
                    names[1]
                ),
                binding_help::for_action(a, &p),
            )
        }
        Item::ResetKeys => (tr("menu.keys.reset"), String::new(), tr("menu.keys.reset.help")),
        Item::NativeKbm => (
            tr("menu.keys.native.enabled"),
            tr(if p.native.enabled { "on" } else { "off" }),
            tr("menu.keys.native.help"),
        ),
        Item::KeyContext => (
            tr("menu.keys.context"),
            tr(&format!("menu.keys.context.{}", s.menu.key_context.word())),
            tr("menu.keys.context.help"),
        ),
        Item::KeyLayout => (
            tr("menu.keys.layout"),
            tr(match key_layout(&p) {
                Some(0) => "menu.keys.layout.classic",
                Some(_) => "menu.keys.layout.action",
                None => "menu.keys.layout.custom",
            }),
            tr("menu.keys.layout.help"),
        ),
        Item::PadHeading => (
            tr("menu.pad.title"),
            tr(if !crate::modules::input::gameinput::remap::any_pad() {
                "menu.pad.none"
            } else {
                match last_family() {
                    Family::PlayStation => "menu.pad.playstation",
                    Family::Nintendo => "menu.pad.nintendo",
                    Family::Xbox => "menu.pad.xbox",
                }
            }),
            tr("menu.pad.about"),
        ),
        Item::PadButton(b) => {
            let group = Action::of_name(b.action_name())
                .map_or_else(String::new, |a| tr(&format!("menu.group.{:?}", a.group()).to_ascii_lowercase()));
            (
                pad_label(b),
                pad_sources(&pad_map(&p), b).join(" / "),
                format!(
                    "{group} · {}",
                    locale::format(&tr("menu.pad.help"), &[&pad_label(padmap::Button::Y)])
                ),
            )
        }
        Item::ResetPad => (tr("menu.pad.reset"), String::new(), tr("menu.pad.reset.help")),
        Item::IgnoreKbm => (
            tr("menu.kbm"),
            tr(if kbm_ignore::forced().unwrap_or(p.ignore_kbm) {
                "menu.kbm.pad"
            } else {
                "menu.kbm.active"
            }),
            tr("menu.kbm.help"),
        ),
        Item::MouseEnabled => (
            tr("menu.mouse"),
            tr(if crate::modules::input::gameinput::mouse::enabled() { "on" } else { "off" }),
            tr("menu.mouse.help"),
        ),
        Item::MouseSensitivity => (
            tr("menu.mouse.sensitivity"),
            choice_label(&format!("{}", p.mouse.factor())),
            tr("menu.mouse.sensitivity.help"),
        ),
        Item::MouseInvert => (
            tr("menu.mouse.invert"),
            tr(if p.mouse.invert_y { "on" } else { "off" }),
            tr("menu.mouse.invert.help"),
        ),
        Item::VehicleCamera => (
            tr("menu.mouse.vehicle_camera"),
            tr(vehicle_camera_key(p.mouse.vehicle_camera)),
            tr("menu.mouse.vehicle_camera.help"),
        ),
        Item::WheelInvert => (
            tr("menu.mouse.wheel_invert"),
            tr(if p.mouse.wheel_invert { "on" } else { "off" }),
            tr("menu.mouse.wheel_invert.help"),
        ),
        Item::WheelZoom => (
            tr("menu.mouse.wheel_zoom"),
            tr(if crate::modules::input::gameinput::mouse::zoom::enabled() { "on" } else { "off" }),
            tr("menu.mouse.wheel_zoom.help"),
        ),
        Item::PadMenu => (tr("menu.pad.open"), pad_menu_name(p.menu_open), tr("menu.pad.open.help")),
        Item::Prompts => (tr("menu.prompts"), tr(prompt_key(p.prompts)), tr("menu.prompts.help")),
        Item::PadTriggers => (
            tr("menu.dualsense.triggers"),
            tr(if p.dualsense.adaptive_triggers { "on" } else { "off" }),
            tr("menu.dualsense.help"),
        ),
        Item::PadIntensity => (
            tr("menu.dualsense.intensity"),
            format!("{}%", p.dualsense.trigger_intensity),
            tr("menu.dualsense.intensity.help"),
        ),
        Item::PadLight => (
            tr("menu.dualsense.light"),
            tr(if p.dualsense.light_bar { "on" } else { "off" }),
            tr("menu.dualsense.light.help"),
        ),
        Item::PadHaptics => (
            tr("menu.dualsense.haptics"),
            tr(if p.dualsense.haptics { "on" } else { "off" }),
            tr("menu.dualsense.haptics.help"),
        ),
        Item::PadVibration => (
            tr("menu.dualsense.vibration"),
            format!("{}%", p.dualsense.vibration_intensity),
            tr("menu.dualsense.vibration.help"),
        ),
        Item::Language(c) => (
            match c {
                Choice::System => tr("system"),
                Choice::Lang(l) => l.label(lang::current()).into(),
            },
            if c == lang::choice() { "●".into() } else { String::new() },
            tr("menu.language.help"),
        ),
        Item::SoundDevice => (tr("audio.device"), sound_device(), tr("audio.device.help")),
        Item::SoundVolume => (
            tr("audio.volume"),
            session::volume().map_or_else(|| tr("menu.hint.default"), |v| format!("{v}%")),
            tr("audio.volume.help"),
        ),
        Item::SoundMute => (
            tr("audio.mute_unfocused"),
            tr(if session::mute_unfocused() { "on" } else { "off" }),
            tr("audio.mute_unfocused.help"),
        ),
        Item::SoundChannels => (
            tr("audio.channels"),
            channels_name(audio_endpoint::channels()),
            tr("audio.channels.help"),
        ),
        Item::SoundLatency => (
            tr("audio.latency"),
            tr(&format!("audio.latency.{}", audio::latency().word())),
            tr("audio.latency.help"),
        ),
        Item::Heading(page) => (tr(TABS[page]), String::new(), String::new()),
        Item::Kicker(key) => (tr(key), String::new(), String::new()),
        Item::RenderAt => {
            let (output, render) = kelvaroq_gpu::presentation::upscale::dlss::render_now();
            (format!("{} \u{203a}", tr("menu.render_adjust")), render_at(output, render), render_line(output, render))
        }
        Item::Limiter => (tr("panel.limiter"), String::new(), tr("panel.help.limiter")),
        Item::RenderLine => {
            let (output, render) = kelvaroq_gpu::presentation::upscale::dlss::render_now();
            (render_line(output, render), String::new(), tr("menu.render_examples"))
        }
        Item::Apply => {
            later = true;
            let held: Vec<String> = s
                .opts
                .iter()
                .enumerate()
                .filter_map(|(i, o)| s.menu.staged.get(i).map(|pick| format!("{} \u{2192} {}", title_text(o, false), pick_label(s, o, pick))))
                .collect();
            (tr("menu.apply"), String::new(), held.join(" \u{b7} "))
        }
        Item::Hdr => {
            later = true;
            pending = waits_for_launch(s, item);
            let state = hdr_state(
                kelvaroq_gpu::presentation::display::output_space(),
                hdr::screen_hdr(),
                hdr::output_refused(),
            );
            let own = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            status = format!("{own} \u{b7} {state}");
            hdr_now = Some(state);
            (tr("menu.hdr"), tr(hdr_mode_key(hdr_shown())), tr("menu.hdr.help"))
        }
        Item::HdrPeak => {
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            let value = peak_words(hdr_peak_shown(), screen_peak(hdr::screen_hdr()));
            (tr("menu.hdr_peak"), value, tr("menu.hdr_peak.help"))
        }
        Item::HdrPaper => {
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            let value = locale::format(&tr("menu.hdr.nits"), &[&hdr_paper_shown().to_string()]);
            (tr("menu.hdr_paper_white"), value, tr("menu.hdr_paper_white.help"))
        }
        Item::HdrBlack => {
            later = true;
            pending = waits_for_launch(s, item);
            status = tr(if pending { "menu.status.pending" } else { "menu.status.next" });
            (tr("menu.hdr_black"), black_words(hdr::next_black()), tr("menu.hdr_black.help"))
        }
    };
    if !s.menu.explicit
        && let Item::Setting(i) = item
        && s.menu.staged.get(i).is_some()
    {
        later = true;
        status = tr("menu.apply.waiting");
    }
    if item == Item::Apply {
        status = tr("menu.apply.waiting");
    }
    if matches!(item, Item::PadHeading | Item::Limiter) {
        status.clear();
    }
    let lock = reason(s, item).map(|why| match &hdr_now {
        Some(state) => format!("{state} \u{b7} {why}"),
        None => why,
    });
    let enabled = lock.is_none();
    let mut warned = false;
    if let Item::Setting(i) = item
        && enabled
        && s.opts[i].def.target == Target::FrameGeneration
    {
        let o = &view(s, i);
        warned = multiplier_warning(o).is_some();
        let more = multiplier_status(s, o);
        if !more.is_empty() {
            status.push_str(" · ");
            status.push_str(&more);
        }
    }
    if item == Item::DlssFgRoute
        && enabled
        && unlocker::route_state() == RouteState::Failed
        && let Some(line) = route_run_text()
    {
        status.push_str(" · ");
        status.push_str(&line);
    }
    if item == Item::DlssFgRoute
        && enabled
        && let Some(line) = route_fallback_text()
    {
        status.push_str(" · ");
        status.push_str(&line);
    }
    if let Item::Setting(i) = item
        && enabled
        && matches!(s.opts[i].def.target, Target::OutputSize { .. })
    {
        let o = &s.opts[i];
        let greyed: Vec<usize> = (0..o.def.choices.len()).filter(|&k| choice_reason(s, o, k).is_some()).collect();
        if let Some(more) = output_locked(o, &greyed) {
            status.push_str(" · ");
            status.push_str(&more);
        }
    }
    let control = match item {
        Item::Setting(i) => {
            let o = &view(s, i);
            let picked = o.wanted.map_or(0, |v| v + 1);
            if slider(o) {
                Control::Slider {
                    picked: slider_at(o),
                    last: o.def.choices.len() - 1,
                }
            } else if listed(o) {
                Control::List
            } else {
                let mut names = vec![(tr("menu.hint.default"), true)];
                for (j, c) in o.def.choices.iter().enumerate() {
                    names.push((choice_label(c.text), choice_reason(s, o, j).is_none()));
                }
                Control::Choices { names, picked }
            }
        }
        Item::Bind(a) => Control::Choices {
            names: p
                .layout(s.menu.key_context)
                .keys(a)
                .map(|k| (if k == 0 { "—".into() } else { bindings::key_label(k) }, true))
                .to_vec(),
            picked: s.menu.slot,
        },
        Item::PadButton(b) => Control::Choices {
            names: pad_sources(&pad_map(&p), b).into_iter().map(|name| (name, true)).collect(),
            picked: 0,
        },
        Item::Kicker(_) => Control::Section,
        Item::Limiter => Control::Limiter(Box::new(std::array::from_fn(|i| {
            tr(&format!("panel.limit.{i}"))
        }))),
        Item::Missing(_)
        | Item::Unavailable(_)
        | Item::RenderAt
        | Item::RenderLine
        | Item::Language(_)
        | Item::CycleKey
        | Item::Hotkey
        | Item::ResetKeys
        | Item::PadHeading
        | Item::ResetPad
        | Item::Recommended
        | Item::Restart
        | Item::Apply
        | Item::Reset => Control::Action,
        Item::Hdr => hdr_choices(hdr_shown()),
        Item::HdrPeak => peak_choices(hdr_peak_shown(), screen_peak(hdr::screen_hdr())),
        Item::HdrPaper => paper_choices(hdr_paper_shown()),
        Item::HdrBlack => black_choices(hdr::next_black()),
        Item::SoundVolume => Control::Slider {
            picked: usize::from(session::volume().unwrap_or(100) / 5),
            last: 20,
        },
        Item::SoundMute => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(session::mute_unfocused()),
        },
        Item::SimpleBackground => switch_choices(p.simple_background),
        Item::SimpleTopCenter => switch_choices(p.simple_top_center),
        Item::View => Control::Choices {
            names: vec![(tr("panel.adv.views.0"), true), (tr("panel.adv.views.1"), true)],
            picked: usize::from(p.advanced),
        },
        Item::SimpleClose => switch_choices(p.simple_close),
        Item::PrepOverlay => Control::Choices {
            names: vec![(tr("panel.prep_overlay.badge"), true), (tr("panel.prep_overlay.fullscreen"), true)],
            picked: usize::from(kelvaroq_gpu::overlay::prep_override().unwrap_or(p.prep_fullscreen)),
        },
        Item::BenchSize => Control::Choices {
            names: vec![(tr("panel.bench_sizes.0"), true), (tr("panel.bench_sizes.1"), true)],
            picked: usize::from(p.bench_full),
        },
        Item::Shape => Control::Choices {
            names: kelvaroq_gpu::presentation::display::Shape::ALL.iter().map(|&shape| (tr(shape_key(shape)), shape.verified())).collect(),
            picked: kelvaroq_gpu::presentation::display::next_shape().index(),
        },
        Item::WideUi => Control::Choices {
            names: kelvaroq_gpu::presentation::display::WideUi::ALL
                .iter()
                .map(|&c| (tr(wide_ui_key(c)), true))
                .collect(),
            picked: kelvaroq_gpu::presentation::display::next_wide_ui().index(),
        },
        Item::KeyLayout => Control::Choices {
            names: vec![(tr("menu.keys.layout.classic"), true), (tr("menu.keys.layout.action"), true)],
            picked: key_layout(&p).unwrap_or(usize::MAX),
        },
        Item::IgnoreKbm => Control::Choices {
            names: vec![(tr("menu.kbm.active"), true), (tr("menu.kbm.pad"), true)],
            picked: usize::from(kbm_ignore::forced().unwrap_or(p.ignore_kbm)),
        },
        Item::KeyContext => Control::Choices {
            names: bindings::Context::ALL.iter().map(|c| (tr(&format!("menu.keys.context.{}", c.word())), true)).collect(),
            picked: s.menu.key_context as usize,
        },
        Item::NativeKbm => switch_choices(p.native.enabled),
        Item::MouseEnabled => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(crate::modules::input::gameinput::mouse::enabled()),
        },
        Item::Measure => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(kelvaroq_gpu::diag::session::measuring()),
        },
        Item::FgAuto => switch_choices(automatic::on()),
        Item::CapFrames => Control::Choices {
            names: CAP_FRAMES_WORDS.iter().map(|&key| (tr(key), true)).collect(),
            picked: usize::from(!cap_frames_displayed()),
        },
        Item::DlssRr => switch_choices(dlss_rr_on()),
        Item::Tearing => switch_choices(tearing::next()),
        Item::AntiLag => switch_choices(enabled && kelvaroq_gpu::presentation::antilag::asked()),
        Item::FrameWarp => switch_choices(framewarp::setting()),
        Item::FrameWarpReach => reach_choices(framewarp::reach()),
        Item::FrameWarpEdges => edges_choices(framewarp::edges()),
        Item::Anisotropy => Control::Choices {
            names: anisotropy_names()
                .into_iter()
                .map(|name| (name, true))
                .collect(),
            picked: anisotropy::wanted().index(),
        },
        Item::DlssSharpener => Control::Choices {
            names: sharpener_names()
                .into_iter()
                .map(|name| (name, true))
                .collect(),
            picked: sharpen::wanted().index(),
        },
        Item::MouseInvert => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(p.mouse.invert_y),
        },
        Item::VehicleCamera => Control::Choices {
            names: crate::settings::profile_text::VehicleCamera::ALL.iter().map(|&m| (tr(vehicle_camera_key(m)), true)).collect(),
            picked: crate::settings::profile_text::VehicleCamera::ALL.iter().position(|&m| m == p.mouse.vehicle_camera).unwrap_or(0),
        },
        Item::WheelInvert => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(p.mouse.wheel_invert),
        },
        Item::WheelZoom => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(crate::modules::input::gameinput::mouse::zoom::enabled()),
        },
        Item::PadMenu => Control::Choices {
            names: MenuOpen::ALL.iter().map(|&way| (pad_menu_name(way), true)).collect(),
            picked: MenuOpen::ALL.iter().position(|&way| way == p.menu_open).unwrap_or(0),
        },
        Item::Prompts => Control::Choices {
            names: PromptStyle::ALL.iter().map(|&style| (tr(prompt_key(style)), true)).collect(),
            picked: PromptStyle::ALL.iter().position(|&style| style == p.prompts).unwrap_or(0),
        },
        Item::PadTriggers => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(p.dualsense.adaptive_triggers),
        },
        Item::PadIntensity => Control::Choices {
            names: PadEffectSettings::STEPS.iter().map(|v| (format!("{v}%"), p.dualsense.adaptive_triggers)).collect(),
            picked: PadEffectSettings::STEPS.iter().position(|&v| v == p.dualsense.trigger_intensity).unwrap_or(3),
        },
        Item::PadLight => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(p.dualsense.light_bar),
        },
        Item::PadHaptics => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(p.dualsense.haptics),
        },
        Item::PadVibration => Control::Choices {
            names: PadEffectSettings::STEPS.iter().map(|v| (format!("{v}%"), true)).collect(),
            picked: PadEffectSettings::STEPS.iter().position(|&v| v == p.dualsense.vibration_intensity).unwrap_or(3),
        },
        Item::Dlc => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(p.dlc.enabled),
        },
        Item::DlcAddon(i) => Control::Choices {
            names: vec![(tr("off"), p.dlc.enabled), (tr("on"), p.dlc.enabled)],
            picked: usize::from(dlc_on(&p, i)),
        },
        Item::DlssFgRoute => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(s.menu.launch.unwrap_or_else(super::editor::startup).fg_route),
        },
        Item::XefgMfg => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(!s.menu.launch.unwrap_or_else(super::editor::startup).xefg_mfg_off),
        },
        Item::RayTracing => Control::Choices {
            names: vec![(tr("off"), true), (tr("on"), true)],
            picked: usize::from(!s.menu.launch.unwrap_or_else(super::editor::startup).rt_off),
        },
        Item::RtOffLight => Control::Choices {
            names: vec![(tr("rt_off_light.uniform"), true), (tr("off"), true)],
            picked: usize::from(
                s.menu
                    .launch
                    .unwrap_or_else(super::editor::startup)
                    .light_off,
            ),
        },
        Item::ScreenEffect(at) => screen_effects::choices(s, at),
        Item::Priority | Item::Cores | Item::Ecores | Item::PipelineWorkers | Item::KeepAwake | Item::MfgUnlocker => {
            let (names, picked) = perf_choices(s, item).unwrap_or_default();
            Control::Choices { names: names.into_iter().map(|name| (name, true)).collect(), picked }
        }
        Item::SoundChannels => Control::Choices {
            names: CHANNELS.iter().map(|&c| (channels_name(c), true)).collect(),
            picked: CHANNELS.iter().position(|&c| c == audio_endpoint::channels()).unwrap_or(0),
        },
        Item::SoundLatency => Control::Choices {
            names: LATENCIES.iter().map(|l| (tr(&format!("audio.latency.{}", l.word())), true)).collect(),
            picked: LATENCIES.iter().position(|&l| l == audio::latency()).unwrap_or(0),
        },
        _ => Control::Step,
    };
    Detail {
        line: Line {
            badge: badge_key(pending, enabled, warned).map_or_else(String::new, tr),
            control,
            label,
            value,
            enabled,
        },
        help,
        status: lock.unwrap_or(status),
        later,
    }
}

fn sharpener_names() -> Vec<String> {
    sharpen::Sharpener::ALL
        .iter()
        .map(|s| tr(&format!("menu.dlss_sharpener.{}", s.word())))
        .collect()
}

fn switch_choices(on: bool) -> Control {
    Control::Choices { names: vec![(tr("off"), true), (tr("on"), true)], picked: usize::from(on) }
}

fn reach_choices(tenths: u32) -> Control {
    use framewarp::{REACH_DEFAULT, REACHES};
    let at = |t: u32| REACHES.iter().position(|&r| r == t);
    Control::Choices {
        names: REACHES.iter().map(|&r| (degrees(r), true)).collect(),
        picked: at(tenths).or_else(|| at(REACH_DEFAULT)).unwrap_or(0),
    }
}

fn edges_choices(edges: framewarp::Edges) -> Control {
    use framewarp::Edges;
    Control::Choices {
        names: Edges::ALL.iter().map(|&e| (edges_name(e), true)).collect(),
        picked: Edges::ALL.iter().position(|&e| e == edges).unwrap_or(0),
    }
}

fn anisotropy_names() -> Vec<String> {
    anisotropy::Level::ALL
        .iter()
        .map(|&level| match level {
            anisotropy::Level::Auto => tr("menu.anisotropy.auto"),
            _ => format!("{}\u{d7}", level.taps()),
        })
        .collect()
}

fn fg_auto_lock(forced: Option<bool>) -> Option<String> {
    forced.map(|_| locale::format(&tr("menu.status.forced"), &["KELVAROQ_FG_AUTO"]))
}

const CAP_FRAMES_WORDS: [&str; 2] = ["menu.cap_frames.displayed", "menu.cap_frames.rendered"];

fn cap_frames_displayed() -> bool {
    kelvaroq_gpu::submission::frame::displayed_cap_enabled()
}

fn cap_frames_lock(forced: Option<bool>) -> Option<String> {
    forced.map(|_| locale::format(&tr("menu.status.forced"), &["KELVAROQ_FPS_CAP_DISPLAYED"]))
}

pub(super) fn rate_at_once() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| rate_at_once_of(std::env::var("KELVAROQ_F10_RATE_AT_ONCE").ok().as_deref()))
}

fn rate_at_once_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) fn given_at_once(o: &Opt) -> bool {
    o.def.key == "frame_rate" && rate_at_once()
}

fn rate_series(o: &Opt) -> Option<String> {
    if o.def.key != "frame_rate" {
        return None;
    }
    let limit = o.written().filter(|v| (1.0..1000.0).contains(v))?;
    let displayed = cap_frames_displayed() && o.env.is_none();
    series_text(limit, kelvaroq_gpu::submission::frame::pictures_now(), displayed)
}

fn series_text(limit: f64, pictures: u32, displayed: bool) -> Option<String> {
    if pictures < 2 {
        return None;
    }
    let n = f64::from(pictures);
    let (shown, rendered) = if displayed { (limit, limit / n) } else { (limit * n, limit) };
    let rate = |v: f64| {
        let tenths = (v * 10.0).round() / 10.0;
        let whole = (tenths - tenths.round()).abs() < 1e-6;
        choice_label(&if whole { format!("{tenths:.0}") } else { format!("{tenths:.1}") })
    };
    Some(locale::format(&tr("menu.cap_frames.series"), &[&rate(shown), &rate(rendered), &pictures.to_string()]))
}

fn fg_suspended_status(reason: automatic::Reason, base: f64) -> String {
    let why = match reason {
        automatic::Reason::VramShort => tr("panel.fg_suspended.vram"),
        _ => locale::format(&tr("panel.fg_suspended.low_base"), &[&format!("{:.0}", automatic::SUSPEND_UNDER_FPS)]),
    };
    format!(
        "{} \u{b7} {why} \u{b7} {} {}",
        tr("panel.fg_suspended"),
        choice_label(&format!("{base:.1}")),
        tr("panel.adv.fps")
    )
}

fn fg_suspended_at() -> Option<f64> {
    let r = automatic::report();
    (r.state == automatic::State::Suspended).then_some(r.base_fps).flatten()
}

fn dlss_rr_on() -> bool {
    rr::forced().unwrap_or_else(rr::setting)
}

fn dlss_rr_why_key(reason: RrReason) -> Option<&'static str> {
    Some(match reason {
        RrReason::On | RrReason::Waiting | RrReason::OffByPlayer | RrReason::OffByEnv => return None,
        RrReason::NoDlss => "menu.dlss_rr.why.no_dlss",
        RrReason::DriverOld => "menu.dlss_rr.why.driver_old",
        RrReason::ModelMissing => "menu.dlss_rr.why.model_missing",
        RrReason::NotAvailable => "menu.dlss_rr.why.not_available",
        RrReason::UpscalerNotDlss => "menu.dlss_rr.why.upscaler_not_dlss",
        RrReason::RtOff => "menu.dlss_rr.why.rt_off",
        RrReason::NotHdr => "menu.dlss_rr.why.not_hdr",
        RrReason::CardMemory => "menu.dlss_rr.why.card_memory",
        RrReason::NoCamera => "menu.dlss_rr.why.no_camera",
        RrReason::GuidesMissing => "menu.dlss_rr.why.guides_missing",
        RrReason::GuidesFailed | RrReason::CreateFailed | RrReason::EvaluateFailed => "menu.dlss_rr.why.failed",
    })
}

fn dlss_rr_lock(forced: Option<bool>, locked: Option<RrReason>) -> Option<String> {
    if forced.is_some() {
        return Some(locale::format(&tr("menu.status.forced"), &["KELVAROQ_DLSS_RR"]));
    }
    locked.map(|reason| dlss_rr_why_key(reason).map_or_else(|| reason.english().to_owned(), tr))
}

fn dlss_rr_status(r: &rr::Report) -> Option<String> {
    if r.running {
        return Some(tr("menu.dlss_rr.running"));
    }
    match r.reason {
        RrReason::NoCamera | RrReason::GuidesMissing => dlss_rr_why_key(r.reason).map(tr),
        _ => None,
    }
}

fn dlc_on(p: &profile::Profile, i: u8) -> bool {
    p.dlc.owned(usize::from(i))
}

fn bind_label(name: &str) -> String {
    let family = match last_family() {
        Family::PlayStation => Some("ps"),
        Family::Nintendo => Some("nx"),
        Family::Xbox => None,
    };
    family
        .and_then(|f| locale::get(lang::current(), &format!("bind.{f}.{name}")))
        .map_or_else(|| tr(&format!("bind.{name}")), str::to_owned)
}

pub(super) fn pad_label(b: padmap::Button) -> String {
    bind_label(b.action_name())
}

fn pad_map(p: &profile::Profile) -> PadMap {
    if *profile::PAD_FIXED { PadMap::default() } else { p.pad }
}

fn pad_sources(map: &PadMap, console: padmap::Button) -> Vec<String> {
    let names: Vec<String> = map.sources(console).map(pad_label).collect();
    if names.is_empty() { vec!["—".into()] } else { names }
}

fn sound_device() -> String {
    let Some((id, name)) = audio_endpoint::chosen() else {
        return tr("audio.default");
    };
    let outputs = session::outputs();
    let listed = outputs.iter().find(|(o, _)| o.eq_ignore_ascii_case(&id));
    match listed {
        Some((_, name)) if !name.is_empty() => name.clone(),
        Some(_) => id,
        None => locale::format(&tr("audio.unplugged"), &[name.as_deref().unwrap_or(&id)]),
    }
}

fn channels_name(c: Channels) -> String {
    match c {
        Channels::Auto => tr("audio.channels.auto"),
        Channels::Stereo => tr("audio.channels.stereo"),
        other => other.word().into(),
    }
}

pub(super) fn pad_menu_name(way: MenuOpen) -> String {
    match way {
        MenuOpen::Auto => tr("menu.pad.open.auto"),
        MenuOpen::Guide => tr("menu.pad.open.guide"),
        MenuOpen::ViewMenu => match last_family() {
            Family::PlayStation => "Create + Options".into(),
            Family::Nintendo => "\u{2212} + +".into(),
            Family::Xbox => tr("menu.pad.open.view_menu"),
        },
        MenuOpen::Off => tr("off"),
    }
}

fn vehicle_camera_key(mode: crate::settings::profile_text::VehicleCamera) -> &'static str {
    use crate::settings::profile_text::VehicleCamera;
    match mode {
        VehicleCamera::Auto => "menu.mouse.vehicle_camera.auto",
        VehicleCamera::Free => "menu.mouse.vehicle_camera.free",
        VehicleCamera::Console => "menu.mouse.vehicle_camera.console",
    }
}

fn rt_off_light_visible(rt_off: bool, tier: Option<i32>) -> bool {
    rt_off || tier.is_some_and(|tier| tier < 11)
}

fn rt_off_note(
    on: bool,
    running: kelvaroq_gpu::raytracing::structures::Standing,
    note: Option<&str>,
) -> bool {
    use kelvaroq_gpu::raytracing::structures::Standing;
    note.map(str::trim) != Some("0")
        && (!on
            || matches!(
                running,
                Standing::OffBySettings | Standing::BelowTier11(_) | Standing::SetupFailed
            ))
}

pub(super) fn waits_for_launch(s: &State, item: Item) -> bool {
    use super::editor;
    let l = s.menu.launch.unwrap_or_else(editor::startup);
    let start = editor::startup();
    match item {
        Item::Setting(i) => {
            let o = &s.opts[i];
            matches!(o.when(s.live), TakesEffect::Start(_)) && o.wanted != o.running
        }
        Item::Preset => l.preset != start.preset,
        Item::Vram => l.limit != start.limit,
        Item::TextureBudget => l.texture_budget != start.texture_budget,
        Item::AliasShare => l.alias_share != start.alias_share,
        Item::DlssFgRoute => l.fg_route != start.fg_route,
        Item::XefgMfg => l.xefg_mfg_off != start.xefg_mfg_off,
        Item::RayTracing => l.rt_off != start.rt_off,
        Item::RtOffLight => l.light_off != start.light_off,
        Item::ScreenEffect(at) => {
            let at = usize::from(at);
            l.effects_off[at] != start.effects_off[at] && !super::super::effects::live_row(at)
        }
        Item::MfgUnlocker => l.mfg_unlocker_off != start.mfg_unlocker_off,
        Item::Cores => l.placement != start.placement,
        Item::Ecores => l.ecores != start.ecores,
        Item::PipelineWorkers => l.workers != start.workers,
        Item::KeepAwake => l.keep_awake_off != start.keep_awake_off,
        Item::Console => l.console != start.console,
        Item::Hdr => hdr::next_mode() != hdr::chosen().0,
        Item::HdrPeak => hdr::next_peak() != hdr::chosen().1,
        Item::HdrPaper => hdr::next_paper() != hdr::chosen_tone().0,
        Item::HdrBlack => hdr::next_black() != hdr::chosen_tone().1,
        Item::Dlc | Item::DlcAddon(_) => {
            let (file, at_start) = (profile::current().dlc, crate::modules::online::xstore::dlc_at_start());
            match item {
                Item::DlcAddon(i) => file.off.get(usize::from(i)) != at_start.off.get(usize::from(i)),
                _ => file.enabled != at_start.enabled,
            }
        }
        _ => false,
    }
}

fn badge_key(pending: bool, enabled: bool, warned: bool) -> Option<&'static str> {
    if pending && enabled {
        Some("menu.badge.next")
    } else if warned {
        Some("fg.warning.badge")
    } else {
        None
    }
}

pub(super) fn key_layout(p: &profile::Profile) -> Option<usize> {
    if p.keys == crate::settings::bindings::Bindings::classic() {
        Some(0)
    } else if p.keys == crate::settings::bindings::Bindings::action() {
        Some(1)
    } else {
        None
    }
}

fn factor(percent: u8) -> String {
    let text = format!("{}", f32::from(percent) / 100.0);
    let text = if lang::current().comma() { text.replace('.', ",") } else { text };
    format!("{text}\u{d7}")
}

fn bench_place_key(n: usize) -> String {
    match n {
        0..=3 => format!("panel.corners.{n}"),
        n => format!("panel.centers.{}", n.min(5) - 4),
    }
}

fn wide_ui_key(choice: kelvaroq_gpu::presentation::display::WideUi) -> &'static str {
    use kelvaroq_gpu::presentation::display::WideUi;
    match choice {
        WideUi::Edges => "menu.wide_ui.edges",
        WideUi::Centred => "menu.wide_ui.centered",
    }
}

fn shape_key(shape: kelvaroq_gpu::presentation::display::Shape) -> &'static str {
    use kelvaroq_gpu::presentation::display::Shape;
    match shape {
        Shape::Own => "menu.shape.16_9",
        Shape::Screen => "menu.shape.screen",
        Shape::Wide21 => "menu.shape.21_9",
        Shape::Wide32 => "menu.shape.32_9",
    }
}

fn shape_status(s: &State, shape: kelvaroq_gpu::presentation::display::Shape) -> String {
    use kelvaroq_gpu::device::console::{self, Console};
    use kelvaroq_gpu::presentation::display::{self, Output, WideUi};
    let series_s = console::current() == Console::SeriesS;
    let (size, pool) = match display::output_for(shape) {
        Output::Wide { stage, scene } => {
            let layout = match display::next_wide_ui() {
                WideUi::Centred => kelvaroq_game::output::plan_centred_pool(stage, scene),
                WideUi::Edges => kelvaroq_game::output::plan_wide_pool(stage, scene),
            };
            (layout.output, layout.pool)
        }
        Output::Listed(bounds) => {
            let size = kelvaroq_game::output::listed_inside(bounds);
            (size, kelvaroq_game::output::size_pool(kelvaroq_game::output::legacy_ui(series_s, size), size))
        }
        Output::Default => {
            let own = kelvaroq_game::output::console_output(series_s);
            let size = s
                .opts
                .iter()
                .find(|o| matches!(o.def.target, Target::OutputSize { .. }))
                .and_then(|o| o.wanted.and_then(|k| o.def.choices.get(k)))
                .map_or(own, |c| {
                    let (w, h) = kelvaroq_game::settings::unpack_size(c.value);
                    [w, h]
                });
            let pool = kelvaroq_game::output::plan_ui_pool(series_s, size).map_or(kelvaroq_game::output::stock(series_s).pool, |l| l.pool);
            (size, pool)
        }
    };
    let (rw, rh) = dlss::render_size_asked(size[0] as i32, size[1] as i32);
    locale::format(&tr("menu.shape.status"), &[&format!("{rw}\u{a0}\u{d7}\u{a0}{rh}"), &(pool >> 20).to_string()])
}
