// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};

pub const SILENT: f32 = 1.0e-5;
pub const SOUNDS: f32 = 1.0e-3;
pub const JUMP: f32 = 0.1;
pub const GAP_MOST: u32 = 5;
pub const CADENCE_WINDOW_NS: u64 = 500_000_000;
const CADENCE_SPAN_LEAST_NS: u64 = CADENCE_WINDOW_NS / 5;
const CADENCE_FILLS: usize = 128;
pub const MIXER_STILL_NS: u64 = 20_000_000;

#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    last: Option<f32>,
    silent_run: u32,
    sounded: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub gap: bool,
    pub edge_jump: bool,
    pub edge: bool,
    pub inside_jumps: u32,
    pub pairs: u32,
    pub silent: bool,
    pub sounds: bool,
}

impl Watch {
    pub fn period(&mut self, samples: &[f32]) -> Seen {
        let mut seen = Seen { silent: true, ..Seen::default() };
        let Some(&first) = samples.first() else { return seen };
        let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let steps: f32 = samples.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        let pairs = samples.len().saturating_sub(1);
        let mean_step = if pairs > 0 { steps / pairs as f32 } else { 0.0 };
        let quiet = mean_step < JUMP / 10.0;
        if quiet {
            seen.inside_jumps = samples.windows(2).filter(|w| (w[1] - w[0]).abs() >= JUMP).count() as u32;
        }
        seen.pairs = pairs as u32;
        if let Some(last) = self.last {
            seen.edge = true;
            seen.edge_jump = quiet && (first - last).abs() >= JUMP;
        }
        seen.silent = peak < SILENT;
        seen.sounds = peak >= SOUNDS;
        if peak < SILENT {
            if self.sounded {
                self.silent_run = self.silent_run.saturating_add(1);
            }
        } else {
            if peak >= SOUNDS {
                seen.gap = self.sounded && (1..=GAP_MOST).contains(&self.silent_run);
                self.sounded = true;
            }
            self.silent_run = 0;
        }
        self.last = samples.last().copied();
        seen
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub now: u64,
    pub frames: u64,
    pub mixer_consumed: u64,
    pub rings_left_empty: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapFacts {
    pub fps: Option<f64>,
    pub mixer_still: bool,
    pub ring_left_empty: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MixWatch {
    silent_run: u32,
    sounded: bool,
    cadence: [(u64, u64); CADENCE_FILLS],
    next: usize,
    kept: usize,
    still_most: u64,
    rings_before: u64,
    rings_last: u64,
}

impl Default for MixWatch {
    fn default() -> Self {
        MixWatch {
            silent_run: 0,
            sounded: false,
            cadence: [(0, 0); CADENCE_FILLS],
            next: 0,
            kept: 0,
            still_most: 0,
            rings_before: 0,
            rings_last: 0,
        }
    }
}

impl MixWatch {
    pub fn fill(&mut self, all_silent: bool, any_sounds: bool, probe: Probe) -> Option<GapFacts> {
        let facts = self.judge(all_silent, any_sounds, probe);
        self.cadence[self.next] = (probe.now, probe.frames);
        self.next = (self.next + 1) % CADENCE_FILLS;
        self.kept = (self.kept + 1).min(CADENCE_FILLS);
        self.rings_last = probe.rings_left_empty;
        facts
    }

    fn judge(&mut self, all_silent: bool, any_sounds: bool, probe: Probe) -> Option<GapFacts> {
        if all_silent {
            if self.sounded {
                if self.silent_run == 0 {
                    self.rings_before = self.rings_last;
                    self.still_most = 0;
                }
                self.silent_run = self.silent_run.saturating_add(1);
                if probe.mixer_consumed != 0 {
                    let still = probe.now.saturating_sub(probe.mixer_consumed);
                    self.still_most = self.still_most.max(still);
                }
            }
            return None;
        }
        let mut gap = None;
        if any_sounds {
            if self.sounded && (1..=GAP_MOST).contains(&self.silent_run) {
                gap = Some(GapFacts {
                    fps: self.fps(probe.now, probe.frames),
                    mixer_still: self.still_most >= MIXER_STILL_NS,
                    ring_left_empty: probe.rings_left_empty > self.rings_before,
                });
            }
            self.sounded = true;
        }
        self.silent_run = 0;
        gap
    }

    fn fps(&self, now: u64, frames: u64) -> Option<f64> {
        let oldest = (0..self.kept)
            .map(|i| self.cadence[(self.next + CADENCE_FILLS - self.kept + i) % CADENCE_FILLS])
            .find(|&(at, _)| now.saturating_sub(at) <= CADENCE_WINDOW_NS)?;
        let span = now.checked_sub(oldest.0).filter(|&span| span >= CADENCE_SPAN_LEAST_NS)?;
        Some(frames.saturating_sub(oldest.1) as f64 * 1e9 / span as f64)
    }
}

pub struct Counts {
    periods: AtomicU64,
    gaps: AtomicU64,
    edges: AtomicU64,
    edge_jumps: AtomicU64,
    pairs: AtomicU64,
    inside_jumps: AtomicU64,
    mix_gaps: AtomicU64,
    mix_fps_known: AtomicU64,
    mix_fps_low: AtomicU64,
    mix_fps_high: AtomicU64,
    mix_mixer_still: AtomicU64,
    mix_ring_empty: AtomicU64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub periods: u64,
    pub gaps: u64,
    pub edges: u64,
    pub edge_jumps: u64,
    pub pairs: u64,
    pub inside_jumps: u64,
    pub mix_gaps: u64,
    pub mix_fps_milli: Option<(u64, u64)>,
    pub mix_mixer_still: u64,
    pub mix_ring_empty: u64,
}

impl Default for Counts {
    fn default() -> Self {
        Counts::new()
    }
}

impl Counts {
    pub const fn new() -> Counts {
        Counts {
            periods: AtomicU64::new(0),
            gaps: AtomicU64::new(0),
            edges: AtomicU64::new(0),
            edge_jumps: AtomicU64::new(0),
            pairs: AtomicU64::new(0),
            inside_jumps: AtomicU64::new(0),
            mix_gaps: AtomicU64::new(0),
            mix_fps_known: AtomicU64::new(0),
            mix_fps_low: AtomicU64::new(u64::MAX),
            mix_fps_high: AtomicU64::new(0),
            mix_mixer_still: AtomicU64::new(0),
            mix_ring_empty: AtomicU64::new(0),
        }
    }

    pub fn add_mix_gap(&self, facts: GapFacts) {
        self.mix_gaps.fetch_add(1, Ordering::Relaxed);
        if let Some(fps) = facts.fps {
            let milli = (fps * 1000.0).round() as u64;
            self.mix_fps_known.fetch_add(1, Ordering::Relaxed);
            self.mix_fps_low.fetch_min(milli, Ordering::Relaxed);
            self.mix_fps_high.fetch_max(milli, Ordering::Relaxed);
        }
        self.mix_mixer_still.fetch_add(u64::from(facts.mixer_still), Ordering::Relaxed);
        self.mix_ring_empty.fetch_add(u64::from(facts.ring_left_empty), Ordering::Relaxed);
    }

    pub fn add(&self, s: Seen) {
        self.periods.fetch_add(1, Ordering::Relaxed);
        self.gaps.fetch_add(u64::from(s.gap), Ordering::Relaxed);
        self.edges.fetch_add(u64::from(s.edge), Ordering::Relaxed);
        self.edge_jumps.fetch_add(u64::from(s.edge_jump), Ordering::Relaxed);
        self.pairs.fetch_add(u64::from(s.pairs), Ordering::Relaxed);
        self.inside_jumps.fetch_add(u64::from(s.inside_jumps), Ordering::Relaxed);
    }

    pub fn take(&self) -> Taken {
        Taken {
            periods: self.periods.swap(0, Ordering::Relaxed),
            gaps: self.gaps.swap(0, Ordering::Relaxed),
            edges: self.edges.swap(0, Ordering::Relaxed),
            edge_jumps: self.edge_jumps.swap(0, Ordering::Relaxed),
            pairs: self.pairs.swap(0, Ordering::Relaxed),
            inside_jumps: self.inside_jumps.swap(0, Ordering::Relaxed),
            mix_gaps: self.mix_gaps.swap(0, Ordering::Relaxed),
            mix_fps_milli: {
                let known = self.mix_fps_known.swap(0, Ordering::Relaxed);
                let low = self.mix_fps_low.swap(u64::MAX, Ordering::Relaxed);
                let high = self.mix_fps_high.swap(0, Ordering::Relaxed);
                (known > 0 && low <= high).then_some((low, high))
            },
            mix_mixer_still: self.mix_mixer_still.swap(0, Ordering::Relaxed),
            mix_ring_empty: self.mix_ring_empty.swap(0, Ordering::Relaxed),
        }
    }
}

impl Taken {
    pub fn words(&self) -> String {
        if self.periods == 0 {
            return String::new();
        }
        format!(
            "; the title's samples: {} object periods, gaps {} (sound back after 10 to 50 ms of exact silence), jumps at \
             a period's edge {} of {}, inside {} of {} pairs; mix gaps {} (every object silent together for 10 to 50 ms, \
             then sound again{})",
            self.periods,
            self.gaps,
            self.edge_jumps,
            self.edges,
            self.inside_jumps,
            self.pairs,
            self.mix_gaps,
            self.mix_facts()
        )
    }

    fn mix_facts(&self) -> String {
        if self.mix_gaps == 0 {
            return String::new();
        }
        let fps = |milli: u64| milli as f64 / 1000.0;
        let cadence = match self.mix_fps_milli {
            Some((low, high)) if low == high => format!("the title at {:.1} fps", fps(low)),
            Some((low, high)) => format!("the title at {:.1} to {:.1} fps", fps(low), fps(high)),
            None => "the title's frame rate not known".to_owned(),
        };
        format!(
            "; {cadence} the half second before, {} with the mixer's XMA reads stopped {} ms or more, \
             {} with an XMA ring left empty past a mixer tick",
            self.mix_mixer_still,
            MIXER_STILL_NS / 1_000_000,
            self.mix_ring_empty
        )
    }
}
