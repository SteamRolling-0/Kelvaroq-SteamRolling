// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};

use super::dlssfg::Generator;
use super::{automatic, dlssfg, xefg};
use crate::device::console::{self, Console};
use crate::presentation::display;
use crate::presentation::upscale::{dlss, fsr, sharpen, xess};

type Size = [u32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picture {
    output: Option<Size>,
    render: Option<Size>,
    aa: &'static str,
}

impl Picture {
    fn observed(
        evaluated: [bool; 3],
        title_aa: bool,
        sizes: Option<[u32; 4]>,
        output: Option<Size>,
    ) -> Self {
        let known = |size: &Size| !size.contains(&0);
        let provider = match evaluated {
            [true, false, false] => Some("dlss"),
            [false, true, false] => Some("fsr"),
            [false, false, true] => Some("xess"),
            _ => None,
        };
        let dispatch = provider.and(sizes);
        let title = title_aa && evaluated == [false; 3];
        Self {
            output: dispatch.map(|[_, _, w, h]| [w, h]).or(output).filter(known),
            render: dispatch.map(|[w, h, _, _]| [w, h]).filter(known),
            aa: provider.unwrap_or(if title { "title" } else { "unknown" }),
        }
    }

    fn resolution(self, before: Self) -> &'static str {
        if self.output.is_none()
            || before.output.is_none()
            || self.render.is_none()
            || before.render.is_none()
        {
            return "unknown";
        }
        let same_output = self.output == before.output;
        let same_render = self.render == before.render;
        if same_output && same_render {
            "same"
        } else {
            "different"
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Generation {
    request: (&'static str, u32),
    automatic: bool,
    running: Option<Generator>,
    each: u32,
    suspension: Option<automatic::Reason>,
    unavailable: bool,
}

impl Generation {
    fn current() -> Self {
        let request = dlssfg::request();
        let running = dlssfg::running();
        let suspension = automatic::suspension();
        let unavailable = request.1 != 0
            && running.is_none()
            && suspension.is_none()
            && if xefg::asked() {
                xefg::unavailable().is_some()
            } else {
                dlssfg::offered().is_err()
            };
        Self {
            request,
            automatic: automatic::on(),
            running,
            each: dlssfg::generated_each(),
            suspension,
            unavailable,
        }
    }

    fn state(self) -> &'static str {
        if self.running.is_some() && self.each > 0 {
            "active"
        } else if self.request.1 == 0 {
            "off"
        } else if self.suspension.is_some() {
            "suspended"
        } else if self.unavailable {
            "unavailable"
        } else {
            "waiting"
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    console: Console,
    upscaler_request: (&'static str, f32),
    title_scale: f32,
    selected_scale: Option<f32>,
    sharpness: f32,
    nis_observed: bool,
    picture: Picture,
    generation: Generation,
}

#[derive(Default)]
struct History {
    counters: [u64; 4],
    last: Option<Sample>,
}

impl History {
    fn evaluations(&mut self, now: [u64; 4]) -> [bool; 4] {
        let before = std::mem::replace(&mut self.counters, now);
        [0, 1, 2, 3].map(|i| now[i] != 0 && now[i] != before[i])
    }

    fn transition(&mut self, sample: Sample) -> Option<&'static str> {
        if self.last == Some(sample) {
            return None;
        }
        let before = self.last.replace(sample);
        Some(before.map_or("first", |old| sample.picture.resolution(old.picture)))
    }
}

fn configured(value: Option<&str>) -> Option<Mutex<History>> {
    (value.map(str::trim) == Some("1")).then(Mutex::default)
}

pub(super) fn second(base: f64, shown: f64, world: bool) {
    static HISTORY: OnceLock<Option<Mutex<History>>> = OnceLock::new();
    let Some(history) = HISTORY
        .get_or_init(|| configured(std::env::var("KELVAROQ_FG_CLARITY_DIAG").ok().as_deref()))
    else {
        return;
    };
    let mut history = history.lock().unwrap_or_else(|e| e.into_inner());
    let [dlss_ran, fsr_ran, xess_ran, nis_observed] = history.evaluations([
        dlss::evaluated(),
        fsr::evaluated(),
        xess::evaluated(),
        sharpen::recorded(),
    ]);
    if !world {
        return;
    }
    let picture = Picture::observed(
        [dlss_ran, fsr_ran, xess_ran],
        dlss::TITLE_AA_PICK.active(),
        dlss::last_sizes().map(|(sizes, _)| sizes),
        display::title_output(),
    );
    let generation = Generation::current();
    let sample = Sample {
        console: console::current(),
        upscaler_request: dlss::request(),
        title_scale: dlss::title_own_scale(),
        selected_scale: dlss::on().then(dlss::scale_in_force),
        sharpness: sharpen::strength(),
        nis_observed,
        picture,
        generation,
    };
    let Some(resolution) = history.transition(sample) else {
        return;
    };
    drop(history);

    let size = |s: Option<Size>| s.map_or_else(|| "-".to_owned(), |[w, h]| format!("{w}x{h}"));
    let count = match generation.request.1 {
        0 => "off".to_owned(),
        dlssfg::DYNAMIC => "dynamic".to_owned(),
        n => format!("{}x", n + 1),
    };
    tracing::info!(
        console = ?sample.console,
        requested_upscaler = sample.upscaler_request.0,
        requested_scale = sample.upscaler_request.1,
        title_scale = sample.title_scale,
        selected_scale = ?sample.selected_scale,
        requested_sharpness = sample.sharpness,
        nis_observed,
        output = %size(picture.output),
        render = %size(picture.render),
        aa = picture.aa,
        resolution,
        requested_generator = generation.request.0,
        requested_fg = %count,
        automatic = generation.automatic,
        fg = generation.state(),
        suspended = generation.suspension.map_or("-", automatic::Reason::word),
        generator = generation.running.map_or("-", Generator::word),
        generated_each = generation.each,
        base_fps = format_args!("{base:.1}"),
        shown_fps = format_args!("{shown:.1}"),
        "frame generation: clarity"
    );
}
