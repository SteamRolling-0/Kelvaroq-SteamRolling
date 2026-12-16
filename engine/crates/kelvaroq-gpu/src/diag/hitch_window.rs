// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::overlay::panel::pacing::{HISTORY, Summary};

const PERIOD: Duration = Duration::from_secs(5);
const MAX_REPORTS: usize = 60;
const MIN_FRAMES: usize = 100;

static COSTS: OnceLock<Costs> = OnceLock::new();

pub(crate) fn start() {
    if std::env::var_os("KELVAROQ_HITCH_WINDOW_DIAG").is_some_and(|v| v == "1") {
        COSTS.get_or_init(Costs::new);
    }
}

#[derive(Clone, Copy)]
struct Cost {
    frame: u64,
    busy_us: u32,
    wait_us: Option<(u32, u32)>,
}

struct Costs {
    slots: Box<[Mutex<Option<Cost>>]>,
}

impl Costs {
    fn new() -> Self {
        Self {
            slots: (0..HISTORY).map(|_| Mutex::new(None)).collect(),
        }
    }

    fn record(&self, cost: Cost) {
        if let Ok(mut slot) = self.slots[cost.frame as usize % HISTORY].try_lock()
            && slot.is_none_or(|old| old.frame < cost.frame)
        {
            *slot = Some(cost);
        }
    }

    fn get(&self, frame: u64) -> Option<Cost> {
        let slot = self.slots[frame as usize % HISTORY].try_lock().ok()?;
        (*slot).filter(|cost| cost.frame == frame)
    }
}

pub(crate) fn measured(frame: u64, busy_ms: f64, wait_us: Option<(u32, u32)>) {
    if let Some(costs) = COSTS.get() {
        let busy_us = (busy_ms * 1000.0).round() as u32;
        costs.record(Cost {
            frame,
            busy_us,
            wait_us,
        });
    }
}

#[derive(Default)]
pub(crate) struct Sampler {
    last: Option<Instant>,
    reports: usize,
    ordered: Vec<f32>,
}

pub(crate) struct Window<'a> {
    ordered: &'a [f32],
    end: Option<u64>,
    costs: &'a Costs,
}

impl Sampler {
    pub(crate) fn capture(
        &mut self,
        newest_first: &[f32],
        end: Option<(Instant, Option<u64>)>,
    ) -> Option<Window<'_>> {
        self.snapshot(COSTS.get(), newest_first, end)
    }

    fn snapshot<'a>(
        &'a mut self,
        costs: Option<&'a Costs>,
        newest_first: &[f32],
        end: Option<(Instant, Option<u64>)>,
    ) -> Option<Window<'a>> {
        let costs = costs?;
        let (at, end) = end?;
        if self.reports >= MAX_REPORTS
            || newest_first.len() < MIN_FRAMES
            || self
                .last
                .is_some_and(|last| at.saturating_duration_since(last) < PERIOD)
        {
            return None;
        }
        self.last = Some(at);
        self.reports += 1;
        self.ordered.clear();
        self.ordered.extend(newest_first.iter().rev().copied());
        Some(Window {
            ordered: &self.ordered,
            end,
            costs,
        })
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Groups {
    hitches: usize,
    longest_run: usize,
    unsent: usize,
    sent: usize,
    busy: usize,
    tied: usize,
    unknown: usize,
    missing_split: usize,
    totals_us: [u64; 3],
}

impl Groups {
    fn include(&mut self, cost: Option<Cost>) {
        self.hitches += 1;
        let Some(Cost {
            busy_us,
            wait_us: Some((unsent, sent)),
            ..
        }) = cost
        else {
            self.unknown += 1;
            self.missing_split += usize::from(cost.is_some());
            return;
        };
        for (sum, us) in self.totals_us.iter_mut().zip([unsent, sent, busy_us]) {
            *sum += u64::from(us);
        }
        if unsent > sent.max(busy_us) {
            self.unsent += 1;
        } else if sent > unsent.max(busy_us) {
            self.sent += 1;
        } else if busy_us > unsent.max(sent) {
            self.busy += 1;
        } else {
            self.tied += 1;
        }
    }
}

impl Window<'_> {
    fn groups(&self, median_ms: f32) -> Groups {
        let mut groups = Groups::default();
        let mut run = 0;
        for (i, &ms) in self.ordered.iter().enumerate() {
            if ms > 2.0 * median_ms {
                run += 1;
                groups.longest_run = groups.longest_run.max(run);
                let back = (self.ordered.len() - 1 - i) as u64;
                let frame = self.end.and_then(|end| end.checked_sub(back));
                groups.include(frame.and_then(|frame| self.costs.get(frame)));
            } else {
                run = 0;
            }
        }
        groups
    }

    pub(crate) fn report(self, panel: Summary) {
        let g = self.groups(panel.median_ms);
        let [unsent_us, sent_us, busy_us] = g.totals_us;
        tracing::info!(
            target: "kelvaroq_gpu::diag::hitch_window",
            "hitch window: end={:?} frames={} seconds={:.3} median_ms={:.4} max_ms={:.3} \
             hitches={} longest_run={} unsent={} sent={} busy={} tied={} unknown={} \
             missing_split={} unsent_us={unsent_us} sent_us={sent_us} busy_us={busy_us}",
            self.end, panel.frames, panel.seconds, panel.median_ms, panel.max_ms,
            g.hitches, g.longest_run, g.unsent, g.sent, g.busy, g.tied, g.unknown, g.missing_split,
        );
    }
}
