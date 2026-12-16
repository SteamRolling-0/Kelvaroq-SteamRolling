// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Instant;

use serde_json::{Value, json};

use super::Opt;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Setup {
    pub series_s: bool,
    pub upscaler: &'static str,
    pub mode: Option<&'static str>,
    pub custom_percent: Option<u32>,
    pub scale_bits: u32,
    pub output: [u32; 2],
    pub frame_generation: Option<(&'static str, u32, bool)>,
    pub ray_tracing: bool,
    pub regeneration: bool,
    pub title_rate: Option<u32>,
    pub cap: Option<u32>,
}

static PLAYER_CAP: AtomicU32 = AtomicU32::new(NO_CAP);
const NO_CAP: u32 = u32::MAX;

pub(super) fn set_player_cap(forced: Option<u32>) {
    PLAYER_CAP.store(forced.filter(|&c| c > 0).unwrap_or(NO_CAP), Relaxed);
}

fn now(opts: &[Opt]) -> Setup {
    use kelvaroq_gpu::presentation::framegen::dlssfg;
    use kelvaroq_gpu::presentation::upscale::dlss;
    let (upscaler, mode, _) = dlss::applied();
    let on = upscaler != "off";
    let custom_percent = dlss::custom_percent().filter(|_| on);
    let title_rate = opts
        .iter()
        .find(|o| o.def.key == "frame_rate")
        .and_then(Opt::value)
        .and_then(|v| (v < 1000.0).then_some(v as u32));
    let cap = PLAYER_CAP.load(Relaxed);
    Setup {
        series_s: kelvaroq_gpu::device::console::current() == kelvaroq_gpu::device::console::Console::SeriesS,
        upscaler,
        mode: on.then_some(if custom_percent.is_some() { "custom" } else { mode }),
        custom_percent,
        scale_bits: if on { dlss::scale_in_force().to_bits() } else { 1.0f32.to_bits() },
        output: dlss::output_size(),
        frame_generation: dlssfg::running()
            .map(|g| (g.word(), dlssfg::generated_each() + 1, dlssfg::dynamic()))
            .filter(|&(_, n, _)| n > 1),
        regeneration: kelvaroq_gpu::presentation::upscale::regeneration::asked(),
        ray_tracing: !kelvaroq_gpu::raytracing::structures::title_shadows_off(),
        title_rate,
        cap: (cap != NO_CAP).then_some(cap),
    }
}

static SEGMENT: Mutex<Option<(Setup, Instant)>> = Mutex::new(None);

pub(super) fn look(opts: &[Opt]) {
    let setup = now(opts);
    kelvaroq_gpu::overlay::limiter::set_cap(setup.cap.or(setup.title_rate));
    let mut segment = SEGMENT.lock().unwrap_or_else(|e| e.into_inner());
    if segment.as_ref().is_some_and(|(s, _)| *s == setup) {
        return;
    }
    kelvaroq_gpu::presentation::framegen::segment::restart();
    *segment = Some((setup, Instant::now()));
}

fn render_of(setup: &Setup) -> ([u32; 2], &'static str) {
    use kelvaroq_gpu::presentation::upscale::dlss;
    match setup.upscaler {
        "off" => (setup.output, "output"),
        "dlss" => dlss::made_render()
            .map(|r| (r, "dlss_feature"))
            .or_else(|| dlss::applied().2.map(|r| (r, "fsr_dispatch")))
            .unwrap_or((setup.output, "output")),
        _ => dlss::applied().2.map_or((setup.output, "output"), |r| (r, "fsr_dispatch")),
    }
}

pub(super) fn value() -> Value {
    let Some((setup, since)) = SEGMENT.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Value::Null;
    };
    let Some(stats) = kelvaroq_gpu::presentation::framegen::segment::stats() else {
        return Value::Null;
    };
    let render = render_of(&setup);
    let mut snapshot = document(&setup, since.elapsed().as_secs(), &stats, render);
    use kelvaroq_gpu::presentation::upscale::regeneration;
    if let Some(fields) = snapshot.as_object_mut()
        && let Some((device, provider)) = regeneration::provider()
    {
        fields.insert("ray_regeneration".into(), json!({
            "device_id": device, "version": provider, "available": !regeneration::failed(),
            "asked": setup.regeneration, "running": regeneration::running(),
        }));
    }
    snapshot
}

pub(super) fn document(
    setup: &Setup,
    since_s: u64,
    stats: &kelvaroq_gpu::presentation::framegen::segment::Stats,
    (render, from): ([u32; 2], &'static str),
) -> Value {
    if stats.seconds < 10 {
        return Value::Null;
    }
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let scale = if setup.output[0] > 0 { f64::from(render[0]) / f64::from(setup.output[0]) } else { 1.0 };
    json!({
        "segment_since_s": since_s,
        "seconds": stats.seconds,
        "base_fps": {
            "median": round(stats.median),
            "low_1pct": stats.low_1pct.map(round),
            "run_average": round(stats.average),
        },
        "console": if setup.series_s { "series-s" } else { "series-x" },
        "upscaler": {
            "running": setup.upscaler,
            "mode": setup.mode,
            "custom_percent": setup.custom_percent,
            "scale": (scale * 1000.0).round() / 1000.0,
        },
        "render": { "width": render[0], "height": render[1], "from": from },
        "output": { "width": setup.output[0], "height": setup.output[1] },
        "frame_generation": setup.frame_generation.map(|(generator, n, dynamic)| json!({
            "generator": generator,
            "multiplier": format!("{n}x"),
            "dynamic": dynamic,
        })),
        "ray_tracing": if setup.ray_tracing { "dxr" } else { "off" },
        "title_rate": setup.title_rate,
        "frame_rate_cap": setup.cap,
    })
}
