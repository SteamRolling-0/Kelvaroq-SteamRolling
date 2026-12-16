// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};

use super::{Opt, Pick, PlayerOption, Target, ffx_gi};

const KEYS: [&str; 5] = [
    ffx_gi::KEY,
    "lighting_quality",
    "mirror_quality",
    "particle_quality",
    "reflection_quality",
];
const LIMIT: u32 = 256;

static TRACE: OnceLock<Mutex<Trace>> = OnceLock::new();

pub(super) fn start() {
    let enabled = std::env::var("KELVAROQ_QUALITY_CHANGE_DIAG").is_ok_and(|v| v.trim() == "1");
    if enabled {
        TRACE.get_or_init(Mutex::default);
    }
    println!(
        "settings       KELVAROQ_QUALITY_CHANGE_DIAG={}",
        u8::from(enabled)
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Initial,
    Held,
    Cancelled,
    NextStart,
    Queued,
    Busy,
    Submitted,
    SubmittedUnchanged,
    Applied,
}

#[derive(Default)]
struct Trace {
    seq: u32,
    busy: [bool; KEYS.len()],
    last: [Option<i32>; KEYS.len()],
    await_reset: bool,
}

impl Trace {
    fn record(&mut self, stage: Stage, i: usize, requested: Pick, observed: Option<i32>) {
        if self.seq == LIMIT {
            return;
        }
        self.seq += 1;
        println!(
            "quality change seq={} stage={stage:?} key={} requested={requested:?} observed={observed:?}",
            self.seq, KEYS[i]
        );
    }
}

fn trace(f: impl FnOnce(&mut Trace)) {
    if let Some(lock) = TRACE.get() {
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        if state.seq < LIMIT {
            f(&mut state);
        }
    }
}

fn index(o: &Opt) -> Option<usize> {
    KEYS.iter().position(|&k| k == o.def.key)
}

pub(super) fn choice(o: &Opt, to: Pick, stage: Stage) {
    trace(|t| {
        if let Some(i) = index(o) {
            if stage == Stage::Queued {
                t.busy[i] = false;
            }
            t.record(stage, i, to, None);
        }
    });
}

pub(super) fn busy(opts: &[Opt]) {
    trace(|t| {
        for o in opts {
            if let Some(to) = o.queued
                && let Some(i) = index(o)
                && !t.busy[i]
            {
                t.busy[i] = true;
                t.record(Stage::Busy, i, to, None);
            }
        }
    });
}

#[derive(Default)]
pub(super) struct Batch {
    fields: [Option<(&'static PlayerOption, Pick)>; KEYS.len()],
}

impl Batch {
    pub(super) fn include(&mut self, o: &Opt) {
        if TRACE.get().is_some()
            && let Some(i) = index(o)
        {
            self.fields[i] = Some((o.def, o.running));
        }
    }

    pub(super) fn submitted(self, changed: bool, read: impl Fn(Target) -> Option<f64>) {
        trace(|t| {
            let stage = if changed {
                Stage::Submitted
            } else {
                Stage::SubmittedUnchanged
            };
            for (i, field) in self.fields.into_iter().enumerate() {
                if let Some((def, requested)) = field {
                    t.await_reset |= changed;
                    t.record(stage, i, requested, read(def.target).map(|v| v as i32));
                }
            }
        });
    }
}

pub(super) fn applied(opts: &[Opt], first: bool, read: impl Fn(Target) -> Option<f64>) {
    trace(|t| {
        for o in opts {
            let Some(i) = index(o) else { continue };
            let observed = read(o.def.target).map(|v| v as i32);
            if first || t.last[i] != observed {
                t.last[i] = observed;
                let stage = if first {
                    Stage::Initial
                } else {
                    Stage::Applied
                };
                t.record(stage, i, o.running, observed);
            }
        }
    });
}

pub fn quality_reset() {
    trace(|t| {
        if std::mem::take(&mut t.await_reset) {
            t.seq += 1;
            println!("quality change seq={} stage=Reset", t.seq);
        }
    });
}
