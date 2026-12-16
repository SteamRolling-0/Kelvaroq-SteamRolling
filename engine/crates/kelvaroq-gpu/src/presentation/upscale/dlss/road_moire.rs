// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};

use super::{Kind, feature_quality, mode_word, perf_quality, succeeded};
use crate::presentation::upscale::rr::{self, Reason, Step};

const MAX_CHANGES: usize = 64;
static TRACE: OnceLock<Option<Mutex<Changes>>> = OnceLock::new();

fn configured(value: Option<&str>) -> Option<Mutex<Changes>> {
    (value.map(str::trim) == Some("1")).then(|| Mutex::new(Changes::default()))
}

pub(super) fn start() {
    TRACE.get_or_init(|| {
        let trace = configured(std::env::var("KELVAROQ_ROAD_MOIRE_DIAG").ok().as_deref());
        tracing::info!(enabled = trace.is_some(), "DLSS: KELVAROQ_ROAD_MOIRE_DIAG");
        trace
    });
}

type Guides = Result<Step, Reason>;

#[derive(Clone, Copy)]
pub(super) enum Outcome {
    TitleAa,
    Skipped(&'static str),
    CreateFailed(Guides),
    Evaluated {
        guides: Guides,
        kind: Kind,
        feature_render: [u32; 2],
        result: u32,
        jitter: [f32; 2],
        motion_scale: [f32; 2],
        reset: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    requested: Kind,
    requested_mode: &'static str,
    output: [u32; 2],
    feature_render: Option<[u32; 2]>,
    attempted: Option<Kind>,
    evaluated: Option<Kind>,
    reason: Option<Reason>,
    failure: Option<&'static str>,
}

impl Mode {
    fn feature_mode(self) -> &'static str {
        self.feature_render
            .map_or("none", |size| mode_word(feature_quality(size, self.output)))
    }
}

struct Sample {
    mode: Mode,
    render: [u32; 2],
    guides: &'static str,
}

impl Sample {
    fn new(
        render: [u32; 2],
        output: [u32; 2],
        scale: f32,
        outcome: Outcome,
        asked: impl FnOnce() -> bool,
    ) -> Self {
        let mut mode = Mode {
            requested: Kind::Super,
            requested_mode: mode_word(perf_quality(scale)),
            output,
            feature_render: None,
            attempted: None,
            evaluated: None,
            reason: None,
            failure: None,
        };
        let guides = match outcome {
            Outcome::TitleAa => {
                mode.failure = Some("title_aa");
                None
            }
            Outcome::Skipped(why) => {
                mode.failure = Some(why);
                None
            }
            Outcome::CreateFailed(guides) => {
                mode.failure = Some("create_failed");
                Some(guides)
            }
            Outcome::Evaluated {
                guides,
                kind,
                feature_render,
                result,
                ..
            } => {
                mode.feature_render = Some(feature_render);
                mode.attempted = Some(kind);
                if succeeded(result) {
                    mode.evaluated = Some(kind);
                } else {
                    mode.failure = Some("evaluate_failed");
                }
                Some(guides)
            }
        };
        let requested = match guides {
            Some(Err(Reason::OffByEnv | Reason::OffByPlayer)) => false,
            Some(_) => true,
            None => asked(),
        };
        if requested {
            mode.requested = Kind::Reconstruction;
            mode.reason = match guides {
                Some(Err(reason)) => Some(reason),
                Some(Ok(_)) if mode.attempted != Some(Kind::Reconstruction) => {
                    Some(Reason::CreateFailed)
                }
                _ => None,
            };
        }
        let guides = match guides {
            Some(Ok(Step::Fresh)) => "fresh",
            Some(Ok(Step::Stale)) => "reused",
            Some(Err(Reason::NoCamera | Reason::GuidesMissing | Reason::GuidesFailed)) => "missing",
            _ => "unused",
        };
        Self {
            mode,
            render,
            guides,
        }
    }
}

#[derive(Default)]
struct Changes {
    last: Option<Mode>,
    count: usize,
}

impl Changes {
    fn next(&mut self, mode: Mode) -> Option<usize> {
        if self.count == MAX_CHANGES || self.last == Some(mode) {
            return None;
        }
        self.last = Some(mode);
        self.count += 1;
        Some(self.count)
    }
}

pub(super) fn title_aa() {
    if let Some(Some(_)) = TRACE.get() {
        let (output, render) = super::render_now();
        record(render, output, Outcome::TitleAa);
    }
}

pub(super) fn record(render: [u32; 2], output: [u32; 2], outcome: Outcome) {
    let Some(Some(trace)) = TRACE.get() else {
        return;
    };
    let sample = Sample::new(render, output, super::scale_in_force(), outcome, rr::asked);
    let mode = sample.mode;
    let change = trace.lock().unwrap_or_else(|e| e.into_inner()).next(mode);
    let Some(change) = change else { return };
    let (jitter, motion_scale, reset) = match outcome {
        Outcome::Evaluated {
            jitter,
            motion_scale,
            reset,
            ..
        } => (Some(jitter), Some(motion_scale), Some(reset)),
        _ => (None, None, None),
    };
    tracing::info!(
        change,
        limit = MAX_CHANGES,
        frame = crate::submission::frame::current(),
        requested_mode = mode.requested_mode,
        requested = mode.requested.name(),
        guides = sample.guides,
        attempted = mode.attempted.map_or("none", Kind::name),
        evaluated = mode.evaluated.map_or("none", Kind::name),
        feature_mode = mode.feature_mode(),
        rr_reason = mode.reason.map_or("none", Reason::word),
        no_evaluation = mode.failure.unwrap_or("none"),
        estimated = matches!(outcome, Outcome::TitleAa),
        render = format_args!("{}x{}", sample.render[0], sample.render[1]),
        feature_render = ?mode.feature_render,
        output = format_args!("{}x{}", mode.output[0], mode.output[1]),
        jitter = ?jitter,
        motion_scale = ?motion_scale,
        reset,
        "DLSS: road moire"
    );
}
