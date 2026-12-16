// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod card;
pub(crate) mod drain;
pub(crate) mod jpeg;
mod pipelines;
mod run;
pub(crate) mod shots;

pub(super) use card::record;

use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::menu::font::{Font, Style};
use super::panel::draw::DrawList;
use super::panel::words::Words;
use super::perf::unified_metrics;
pub(in crate::overlay) use run::Phase;
use run::{Frame, Live, Now, Results, Run};

const READ_EVERY: Duration = Duration::from_secs(1);
const EVERY: Duration = Duration::from_millis(200);
const CARD_FOR: Duration = Duration::from_secs(10);
const CURVE_SECONDS: i64 = 6;
const ZONES: [f64; 5] = [60.0, 60.0, 60.0, 51.0, 60.0];
const ZONE_NAMES: [&str; 5] = ["Abismo Key Road", "Downtown", "Atlantic Coast", "Port Gellhorn Road", "Emerald Spring"];

fn zone_name(zone: usize) -> Option<&'static str> {
    ZONE_NAMES.get(zone.wrapping_sub(1)).copied()
}

pub(super) fn run_dir() -> Option<PathBuf> {
    std::env::var_os("BENCHMARK_RUN_DIR").filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let off = |k: &str| std::env::var(k).is_ok_and(|v| v.trim() == "0");
        let pure = std::env::var_os("BENCHMARK_FRAME_FILE").is_some_and(|v| !v.is_empty()) || off("KELVAROQ_PERF_OVERLAY");
        let on = run_dir().is_some() && !pure && !off("KELVAROQ_BENCH_OVERLAY");
        if run_dir().is_some() {
            tracing::info!(on, pure, "benchmark overlay: a VIrage measure runs");
        }
        on
    })
}

static STARTED: OnceLock<()> = OnceLock::new();
static FEEDING: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static INCOMING: Mutex<Vec<(i64, usize, bool)>> = Mutex::new(Vec::new());
static HZ: AtomicI64 = AtomicI64::new(0);
static FLIGHT_NS: AtomicI64 = AtomicI64::new(0);

pub(crate) fn flight_second() -> Option<i64> {
    let start = FLIGHT_NS.load(Ordering::Relaxed);
    if start == 0 || !ACTIVE.load(Ordering::Relaxed) {
        return None;
    }
    let elapsed = now_ns() - start;
    (elapsed >= 0).then_some(elapsed / 1_000_000_000)
}

static LOOK: Mutex<Option<Arc<Look>>> = Mutex::new(None);
static REVISION: AtomicU64 = AtomicU64::new(0);
static OUTPUT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn frame() {
    static PIPES: OnceLock<()> = OnceLock::new();
    PIPES.get_or_init(|| {
        if let Some(dir) = run_dir() {
            pipelines::start(dir);
            shots::start();
        }
    });
    if !enabled() {
        return;
    }
    STARTED.get_or_init(|| {
        if let Err(e) = std::thread::Builder::new().name("kelvaroq-bench".into()).spawn(watch) {
            tracing::warn!(error = %e, "benchmark overlay: no thread, not shown");
        }
    });
}

pub(crate) fn presented(ticks: i64, swap_chain: usize, generated: bool, hz: i64) {
    if !FEEDING.load(Ordering::Relaxed) {
        return;
    }
    HZ.store(hz, Ordering::Relaxed);
    INCOMING.lock().unwrap_or_else(|e| e.into_inner()).push((ticks, swap_chain, generated));
}

pub(in crate::overlay) fn look() -> Option<Arc<Look>> {
    LOOK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(in crate::overlay) fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay) enum Ask {
    Camera,
    FirstScreens,
    Dialog,
    Other,
}

fn ask_of(text: &str) -> Option<Ask> {
    let after = &text[text.find("\"notice\"")? + "\"notice\"".len()..];
    let after = after.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let word = &after[..after.find('"')?];
    match word {
        "move_camera" => Some(Ask::Camera),
        "wait_first_screens" => Some(Ask::FirstScreens),
        "wait_dialog" => Some(Ask::Dialog),
        w if w.starts_with("wait_") => Some(Ask::Other),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay) struct Said {
    pub title: String,
    pub zone: String,
    pub pass: String,
    pub run: String,
    pub config: String,
    pub loading: String,
    pub warmup: String,
    pub warmup_pass: String,
    pub flight: String,
    pub night: String,
    pub done: String,
    pub left: String,
    pub slow: String,
    pub results: String,
    pub fps: String,
    pub shown: String,
    pub lows: [String; 2],
    pub mean: String,
    pub series: String,
    pub slowest: String,
    pub incomplete: String,
    pub camera: String,
    pub first_screens: String,
    pub dialog: String,
    pub waiting: String,
    pub shaders_ready: String,
    pub shaders_compiled: String,
}

pub(in crate::overlay) fn said() -> Said {
    let t = |key: &str, english: &str| {
        let v = super::perf::translated(key);
        if v == key { english.to_owned() } else { v }
    };
    Said {
        title: t("bench.title", "Benchmark"),
        zone: t("bench.zone", "Zone {0}/{1}"),
        pass: t("bench.pass", "Pass {0}/{1}"),
        run: t("bench.run", "Run {0}/{1}"),
        config: t("bench.config", "Config {0}/{1}"),
        loading: t("bench.phase.loading", "Loading the save"),
        warmup: t("bench.phase.warmup", "Warm-up"),
        warmup_pass: t("bench.warmup_pass", "Warm-up pass"),
        flight: t("bench.phase.flight", "Flight \u{b7} noon"),
        night: t("bench.phase.night", "Flight \u{b7} night"),
        done: t("bench.phase.done", "Finished"),
        left: t("bench.left", "{0} left"),
        slow: t("bench.slow", "Frames over 100 ms"),
        results: t("bench.results", "Results"),
        shown: t("panel.shown", "shown"),
        lows: [
            t("panel.adv.pacing.1", "1% low"),
            t("panel.adv.pacing.2", "0.1% low"),
        ],
        fps: if unified_metrics() {
            t("panel.fps_unit", "FPS")
        } else {
            "FPS".into()
        },
        mean: if unified_metrics() {
            t("bench.rendered_mean", "Mean rendered frame rate")
        } else {
            t("bench.mean", "Average of the zones")
        },
        series: if unified_metrics() {
            t("bench.rendered_series", "Mean rendered rate over {0} runs")
        } else {
            t("bench.series", "Mean of {0} runs")
        },
        slowest: t("bench.slowest", "Slowest zone"),
        incomplete: t("bench.incomplete", "Incomplete run"),
        camera: t("bench.wait_camera", "Waiting to start. Move the camera (mouse or right stick)."),
        first_screens: t("bench.wait_first_screens", "Waiting for you. Get past the game's first screens."),
        dialog: t("bench.wait_dialog", "Waiting for you. Close the game's message."),
        waiting: t("bench.wait_player", "Waiting for you. The run goes on afterwards."),
        shaders_ready: if unified_metrics() {
            t("bench.no_compile", "No pipeline compiled during the run")
        } else {
            t("bench.shaders_ready", "Shaders: ready")
        },
        shaders_compiled: if unified_metrics() {
            t("bench.compiled", "Pipelines compiled during the run: {0}")
        } else {
            t(
                "bench.shaders_compiled",
                "Shaders: {0} compiled during the run",
            )
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::overlay) struct Look {
    pub zone: usize,
    pub zone_name: Option<&'static str>,
    pub zones: usize,
    pub pass: usize,
    pub passes: usize,
    pub round: usize,
    pub rounds: usize,
    pub config: usize,
    pub configs: usize,
    pub warmup_pass: bool,
    pub asked: Option<Ask>,
    pub phase: Phase,
    pub left: Option<f64>,
    pub progress: f32,
    pub now: Now,
    pub settings: String,
    pub results: Option<Results>,
    pub card: f32,
    pub said: Said,
    pub comma: bool,
    pub shaders: String,
}

fn plan(dir: &std::path::Path) -> (Vec<run::Pass>, Option<run::Times>, Option<(usize, usize)>) {
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let text = read("bench-plan.json");
    let compare = text.as_deref().and_then(run::compare);
    let times = read("bench-time.json").and_then(|t| run::times(&t));
    let seconds = |i: usize, zone: usize| {
        std::env::var(format!("BENCHMARK_P{i}_SCENARIO_SECONDS"))
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|s| *s > 0.0)
            .unwrap_or_else(|| ZONES.get(zone.wrapping_sub(1)).copied().unwrap_or(60.0))
    };
    let passes: Vec<run::Pass> = match text.as_deref().and_then(run::plan) {
        Some(planned) => planned
            .into_iter()
            .enumerate()
            .map(|(i, (zone, warmup, round))| run::Pass { zone, warmup, round, seconds: seconds(i + 1, zone) })
            .collect(),
        None => {
            let count = std::env::var("BENCHMARK_PASS_COUNT")
                .ok()
                .and_then(|v| v.trim().parse::<usize>().ok())
                .filter(|&n| (1..=32).contains(&n))
                .unwrap_or(ZONES.len());
            (1..=count).map(|i| run::Pass { zone: i, warmup: false, round: 1, seconds: seconds(i, i) }).collect()
        }
    };
    tracing::info!(
        passes = passes.len(),
        warm_up = passes.iter().filter(|p| p.warmup).count(),
        runs = passes.iter().map(|p| p.round).max().unwrap_or(1),
        clock = times.is_some(),
        config = compare.map_or(0, |c| c.0),
        configs = compare.map_or(0, |c| c.1),
        "benchmark overlay: the run's plan"
    );
    (passes, times, compare)
}

fn now_ns() -> i64 {
    use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut ticks, mut hz) = (0i64, 0i64);
    unsafe {
        QueryPerformanceCounter(&mut ticks);
        QueryPerformanceFrequency(&mut hz);
    }
    run::to_ns(ticks, hz)
}

fn new_lines(path: &std::path::Path, offset: &mut u64, partial: &mut String) -> Vec<String> {
    let Ok(mut file) = std::fs::File::open(path) else { return Vec::new() };
    let Ok(len) = file.metadata().map(|m| m.len()) else { return Vec::new() };
    if len < *offset {
        *offset = 0;
        partial.clear();
    }
    if len == *offset || file.seek(SeekFrom::Start(*offset)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    *offset += bytes.len() as u64;
    partial.push_str(&String::from_utf8_lossy(&bytes));
    let Some(end) = partial.rfind('\n') else { return Vec::new() };
    let lines = partial[..end].lines().map(str::to_owned).collect();
    partial.drain(..=end);
    lines
}

fn settings(w: &Words, evaluated: &mut [u64; 3]) -> String {
    use super::upscaling::{Upscaling, View};
    use crate::presentation::upscale::dlss;
    if unified_metrics() {
        return super::panel::system::latest()
            .map_or_else(String::new, |st| super::panel::ui::settings(&st, true));
    }
    let console = &w.consoles[usize::from(crate::device::console::current() == crate::device::console::Console::SeriesS)];
    let upscaler =
        Upscaling::sample(evaluated).label(w, View::Legend, crate::diag::capture::scene_shown());
    let generated = crate::presentation::framegen::dlssfg::generated_each();
    let generation = match crate::presentation::framegen::dlssfg::running().filter(|_| generated > 0) {
        Some(g) => format!("{} FG {}\u{d7}", g.name(), generated + 1),
        None => format!("FG {}", w.off),
    };
    let rays = if crate::raytracing::structures::requested_but_off()
        || crate::raytracing::structures::title_shadows_off()
    {
        format!("RT {}", w.off)
    } else {
        "RT".to_owned()
    };
    let resolution = match dlss::last_sizes() {
        Some(([_, _, ow, oh], _)) => format!("{ow}\u{d7}{oh}"),
        None => {
            let o = OUTPUT.load(Ordering::Relaxed);
            if o == 0 { String::new() } else { format!("{}\u{d7}{}", o >> 32, o & 0xffff_ffff) }
        }
    };
    [console.as_str(), &upscaler, &generation, &rays, &resolution].iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join(" \u{b7} ")
}

fn asked(dir: &std::path::Path) -> Option<Ask> {
    std::fs::read_to_string(dir.join("bench-notice.json")).ok().as_deref().and_then(ask_of)
}

fn watch() {
    let Some(dir) = run_dir() else { return };
    let path = dir.join("scenario.jsonl");
    let (passes, times, compare) = plan(&dir);
    let mut run = Run::new(passes, times);
    run.unified = unified_metrics();
    let mut drain = drain::Watch::start(&run);
    let (mut offset, mut partial) = (0u64, String::new());
    let mut frames: Vec<Frame> = Vec::new();
    let mut chains: Vec<usize> = Vec::new();
    let mut live = Live::default();
    let mut newest = 0i64;
    let mut results: Option<Results> = None;
    let (mut card_at, mut flown_at): (Option<Instant>, Option<Instant>) = (None, None);
    let mut words = (Words::load(), said());
    let mut settings_line = String::new();
    let mut settings_at: Option<Instant> = None;
    let mut evaluated = [0u64; 3];
    let mut shown = false;
    let mut cost = (Duration::ZERO, 0u32, Instant::now());
    let mut read_at: Option<Instant> = None;
    let mut ask: Option<Ask> = None;
    let mut compiled_at: Option<u64> = None;
    let mut shaders = String::new();
    let mut last: Option<Arc<Look>> = None;
    let mut laid_from: card::LaidFrom = None;
    let mut layout = DrawList::new();
    loop {
        std::thread::sleep(EVERY);
        let began = Instant::now();
        if read_at.is_none_or(|at| at.elapsed() >= READ_EVERY) {
            read_at = Some(began);
            for line in new_lines(&path, &mut offset, &mut partial) {
                if let Some(e) = run::event(&line) {
                    run.push(&e);
                    if let Some(watch) = &mut drain {
                        watch.transition(&run);
                    }
                    if e.kind == "phase" {
                        FLIGHT_NS
                            .store(if e.name == "flight" { e.ns } else { 0 }, Ordering::Relaxed);
                        crate::diag::stall::bench_phase(run.zone, &e.name);
                    }
                    if !unified_metrics()
                        && compiled_at.is_none()
                        && e.kind == "phase"
                        && e.name == "flight"
                        && !run.warmup_pass
                    {
                        compiled_at = Some(crate::pipeline::compiled_total());
                    }
                    if e.kind != "checkpoint" {
                        tracing::info!(zone = run.zone, "benchmark overlay: {} {}", e.kind, e.name);
                    }
                }
            }
            let was = ask;
            ask = asked(&dir).filter(|a| !run.failed && run.finished.is_none() && (*a != Ask::Camera || !run.anchored));
            if ask != was && let Some(a) = ask {
                tracing::info!("benchmark overlay: the launcher asks the player ({a:?}); the overlay says so");
            }
        }
        if let Some(watch) = &mut drain {
            watch.poll();
        }
        let camera = ask == Some(Ask::Camera);
        if (run.events > 0 || camera) && !FEEDING.load(Ordering::Relaxed) {
            FEEDING.store(true, Ordering::Release);
            ACTIVE.store(true, Ordering::Release);
            if camera {
                tracing::info!("benchmark overlay: the plugin waits for the camera to move; the overlay says so");
            }
            tracing::info!(zones = run.zones, seconds = run.total(), "benchmark overlay: the measure began, its panel takes the performance panel's place");
        }
        if !FEEDING.load(Ordering::Relaxed) {
            continue;
        }
        let incoming = std::mem::take(&mut *INCOMING.lock().unwrap_or_else(|e| e.into_inner()));
        let hz = HZ.load(Ordering::Relaxed);
        for (ticks, swap_chain, generated) in incoming {
            let chain = match chains.iter().position(|&c| c == swap_chain) {
                Some(i) => i,
                None => {
                    chains.push(swap_chain);
                    chains.len() - 1
                }
            } as u32;
            let f = Frame { ticks, chain, generated };
            frames.push(f);
            live.push(f);
            newest = newest.max(run::to_ns(ticks, hz));
        }
        live.settle(&run, hz, newest);
        if results.is_none() && (run.flown() || run.finished.is_some() || run.failed) {
            let end = run.windows.last().map_or(0, |w| w.2);
            let waited = flown_at.get_or_insert_with(Instant::now).elapsed();
            let ended = run.finished.is_some() || run.failed || waited >= Duration::from_secs(3);
            if ended && (newest >= end || waited >= Duration::from_millis(1500)) {
                let r = run::compute_series(&run, &frames, hz);
                match (&r.overall, r.headline(unified_metrics()), r.slowest()) {
                    (Some(o), Some(mean), slowest) => tracing::info!(
                        complete = r.complete,
                        series = ?r.series,
                        "benchmark overlay: results: {mean:.2} fps ({}), p95 {:.2} ms, p99 {:.2} ms, {} frames; slowest zone {:?}",
                        if r.series.is_some() { "mean of the runs" } else if unified_metrics() { "rendered" } else { "mean of the zones" },
                        o.p95,
                        o.p99,
                        o.samples,
                        slowest
                    ),
                    _ => tracing::info!(complete = r.complete, frames = frames.len(), "benchmark overlay: no results (no frame in the flights)"),
                }
                results = Some(r);
                if let Some(watch) = &mut drain {
                    watch.stop();
                }
                card_at = Some(Instant::now());
                if let Some(at) = compiled_at {
                    let n = crate::pipeline::compiled_total().saturating_sub(at);
                    shaders = if n == 0 { words.1.shaders_ready.clone() } else { words.1.shaders_compiled.replace("{0}", &n.to_string()) };
                    tracing::info!(compiled = n, "benchmark overlay: pipelines the driver compiled during the flights");
                }
            }
        }
        if unified_metrics()
            && results.is_some()
            && shaders.is_empty()
            && let Some(measured) = pipelines::measured(run.windows.len())
        {
            let n = measured.compiled;
            settings_line = measured.settings;
            shaders = if n == 0 {
                words.1.shaders_ready.clone()
            } else {
                words.1.shaders_compiled.replace("{0}", &n.to_string())
            };
        }
        if (!unified_metrics() || results.is_none())
            && settings_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(2))
        {
            words = (Words::load(), said());
            settings_line = settings(&words.0, &mut evaluated);
            settings_at = Some(Instant::now());
        }
        let card = card_at.map_or(0.0, |at| {
            let t = at.elapsed().as_secs_f32();
            let left = CARD_FOR.as_secs_f32() - t;
            (t / 0.26).min(left / 0.4).clamp(0.0, 1.0)
        });
        if card_at.is_some_and(|at| at.elapsed() >= CARD_FOR) {
            ACTIVE.store(false, Ordering::Release);
            FEEDING.store(false, Ordering::Release);
            super::set_shown(super::Place::Bench, false);
            tracing::info!("benchmark overlay: the results card has shown, the overlay is gone");
            return;
        }
        let total = run.total().max(1.0);
        let now = live.now(hz, newest, CURVE_SECONDS);
        let left = run.seconds_left(now_ns());
        let look = Look {
            zone: run.zone,
            zone_name: zone_name(run.zone),
            zones: run.zones,
            pass: run.pass,
            passes: run.passes.len(),
            round: run.round,
            rounds: run.rounds,
            config: compare.map_or(0, |c| c.0),
            configs: compare.map_or(0, |c| c.1),
            warmup_pass: run.warmup_pass,
            asked: ask,
            phase: run.phase,
            left,
            progress: left.map_or(0.0, |l| (1.0 - l / total) as f32).clamp(0.0, 1.0),
            now,
            settings: settings_line.clone(),
            results: results.clone(),
            card,
            said: words.1.clone(),
            comma: words.0.comma,
            shaders: shaders.clone(),
        };
        if last.as_deref() != Some(&look) {
            let look = Arc::new(look);
            let old = LOOK.lock().unwrap_or_else(|e| e.into_inner()).replace(look.clone());
            drop(old);
            REVISION.fetch_add(1, Ordering::Release);
            last = Some(look);
        }
        card::prepare(&mut laid_from, &mut layout, last.as_ref());
        let visible = super::perf::visible() && last.as_deref().is_some_and(card::shows);
        if visible != shown {
            shown = visible;
            super::set_shown(super::Place::Bench, visible);
        }
        cost.0 += began.elapsed();
        cost.1 += 1;
        if cost.2.elapsed() >= Duration::from_secs(30) {
            tracing::info!(
                rounds = cost.1,
                presents_drawn = card::DRAWN.swap(0, Ordering::Relaxed),
                frames = frames.len(),
                "benchmark overlay: its thread took {:.3} ms a round on average",
                cost.0.as_secs_f64() * 1000.0 / f64::from(cost.1.max(1))
            );
            cost = (Duration::ZERO, 0, Instant::now());
        }
    }
}

fn number(v: f64, digits: usize, comma: bool) -> String {
    if !v.is_finite() {
        return "\u{2013}".to_owned();
    }
    let t = format!("{v:.digits$}");
    if comma { t.replace('.', ",") } else { t }
}

pub(in crate::overlay) fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

pub(in crate::overlay) fn phase_words<'a>(look: &Look, w: &'a Said) -> [&'a str; 2] {
    if look.warmup_pass && look.phase != Phase::Done {
        return [&w.warmup_pass, &w.warmup];
    }
    let one: &str = match look.phase {
        Phase::Loading => &w.loading,
        Phase::Warmup => &w.warmup,
        Phase::Flight => &w.flight,
        Phase::Night => &w.night,
        Phase::Done => &w.done,
    };
    [one, one]
}

pub(in crate::overlay) fn settings_lines(font: &Font, style: Style, text: &str, width: f32) -> Vec<String> {
    const JOINT: &str = " \u{b7} ";
    let parts: Vec<&str> = text.split(JOINT).collect();
    broken(font, style, &parts, JOINT, width)
        .into_iter()
        .flat_map(|line| {
            if font.measure(style, &line, 0.0) <= width {
                return vec![line];
            }
            let words: Vec<&str> = line.split(' ').collect();
            broken(font, style, &words, " ", width)
        })
        .collect()
}

fn broken(font: &Font, style: Style, pieces: &[&str], joint: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for piece in pieces {
        let longer = if line.is_empty() { (*piece).to_owned() } else { format!("{line}{joint}{piece}") };
        if line.is_empty() || font.measure(style, &longer, 0.0) <= width {
            line = longer;
        } else {
            lines.push(std::mem::replace(&mut line, (*piece).to_owned()));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
pub(in crate::overlay) fn look_for_tests() -> Look {
    Look {
        zone: 4,
        zone_name: zone_name(4),
        zones: 5,
        pass: 6,
        passes: 7,
        round: 1,
        rounds: 2,
        config: 2,
        configs: 3,
        warmup_pass: false,
        asked: Some(Ask::FirstScreens),
        phase: Phase::Night,
        left: Some(273.0),
        progress: 0.62,
        now: Now { slow: 3, ..Now::default() },
        settings: "Series X \u{b7} DLSS Performance \u{b7} DLSS FG 2\u{d7} \u{b7} RT \u{b7} 2560\u{d7}1440".to_owned(),
        results: None,
        card: 0.0,
        said: said(),
        comma: false,
        shaders: String::new(),
    }
}

#[cfg(test)]
pub(in crate::overlay) fn results_for_tests() -> Results {
    Results { complete: true, overall: None, zones: Vec::new(), fps_of_zones: Some(30.0), series: None }
}

#[cfg(test)]
pub(in crate::overlay) fn card_shows(look: &Look) -> bool {
    card::shows(look)
}
