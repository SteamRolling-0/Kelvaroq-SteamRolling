// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;

use super::stand::Stand;

pub(super) struct Progress {
    enabled: bool,
    last_pipeline_ms: Option<u64>,
}

impl Progress {
    pub(super) fn from_env() -> Self {
        let asked = std::env::var("KELVAROQ_STALL_PROGRESS_DIAG").ok();
        Self::new(asked.as_deref())
    }

    fn new(asked: Option<&str>) -> Self {
        Self {
            enabled: asked.is_some_and(|value| value.trim() == "1"),
            last_pipeline_ms: None,
        }
    }

    pub(super) fn observe(&mut self, clock: u64, previous: u64, made: u64) {
        if self.enabled && made != previous {
            self.last_pipeline_ms = Some(clock);
        }
    }

    pub(super) fn describe(&self, mut why: String, stand: &Stand, clock: u64, made: u64) -> String {
        if !self.enabled {
            return why;
        }
        let frame_age_ms = stand.stood_ms(clock);
        let _ = write!(
            why,
            "; frame_age_ms={frame_age_ms} pipelines_finished={made} pipeline_age_ms="
        );
        match self.last_pipeline_ms {
            Some(at) => {
                let _ = write!(why, "{}", clock.saturating_sub(at));
            }
            None => why.push_str("unseen"),
        }
        why
    }
}
