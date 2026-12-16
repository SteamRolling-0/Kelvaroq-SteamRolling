// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

use super::stand::STEP_MS;
use crate::device::console::{self, Console};

const MAX_STALLS: u8 = 32;

pub(super) fn start(made: u64) -> Option<Progress> {
    let value = std::env::var("KELVAROQ_PROFILE_STALL_DIAG").ok();
    (enabled(value.as_deref()) && super::context::on())
        .then(|| Progress::new(Some(console::current()), made))
}

fn enabled(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() == "1")
}

pub(super) struct Progress {
    remaining: u8,
    profile: &'static str,
    at_frame: u64,
    latest: u64,
    last_pipeline_ms: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Detail(Option<Sample>);

#[derive(Debug, PartialEq, Eq)]
struct Sample {
    profile: &'static str,
    frame_ms: u64,
    pipelines: u64,
    last_pipeline_ms: Option<u64>,
    resumed: bool,
}

impl Progress {
    fn new(console: Option<Console>, made: u64) -> Self {
        let profile = match console {
            Some(Console::SeriesS) => "series-s",
            Some(Console::SeriesX) => "series-x",
            None => "unknown",
        };
        Self {
            remaining: MAX_STALLS,
            profile,
            at_frame: made,
            latest: made,
            last_pipeline_ms: None,
        }
    }
}

pub(super) fn observe(
    progress: Option<&mut Progress>,
    stood_ms: u64,
    made: u64,
    advanced: bool,
) -> Detail {
    let Some(p) = progress else {
        return Detail(None);
    };
    if p.remaining == 0 {
        return Detail(None);
    }
    if made != p.latest {
        p.latest = made;
        p.last_pipeline_ms = Some(stood_ms);
    }
    let sample = (stood_ms >= STEP_MS).then_some(Sample {
        profile: p.profile,
        frame_ms: stood_ms,
        pipelines: made.saturating_sub(p.at_frame),
        last_pipeline_ms: p.last_pipeline_ms,
        resumed: advanced,
    });
    if advanced {
        if sample.is_some() {
            p.remaining -= 1;
        }
        p.at_frame = made;
        p.last_pipeline_ms = None;
    }
    Detail(sample)
}

impl Detail {
    pub(super) fn report(&self) {
        if self.0.is_some() {
            tracing::warn!(target: "kelvaroq_gpu::diag::stall", "stability{self}");
        }
    }
}

impl fmt::Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(s) = &self.0 else { return Ok(()) };
        write!(
            f,
            "; profile={} frame_stall_ms={} pipelines={} resumed={}",
            s.profile, s.frame_ms, s.pipelines, s.resumed
        )?;
        if let Some(ms) = s.last_pipeline_ms {
            write!(f, " last_pipeline_ms={ms}")?;
        }
        Ok(())
    }
}
