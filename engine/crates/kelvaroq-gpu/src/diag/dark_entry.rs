// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::presentation::{display::Layout, keep_alive::By};

const MAX_LINES: u32 = 128;
const MAX_SOURCE_CHANGES: u32 = 32;

static TRACE: OnceLock<Option<Trace>> = OnceLock::new();

pub(super) fn start() {
    TRACE.get_or_init(|| {
        let trace = configured(std::env::var("KELVAROQ_DARK_ENTRY_DIAG").ok().as_deref());
        if trace.is_some() {
            tracing::info!(
                limit = MAX_LINES,
                diagnostics = cfg!(feature = "diagnostics"),
                "dark entry: tracing enabled (KELVAROQ_DARK_ENTRY_DIAG=1)"
            );
        }
        trace
    });
}

fn configured(value: Option<&str>) -> Option<Trace> {
    (value.map(str::trim) == Some("1")).then(|| Trace {
        start: Instant::now(),
        finished: AtomicBool::new(false),
        progress: Progress::default(),
        journal: Mutex::default(),
    })
}

fn active() -> Option<&'static Trace> {
    TRACE
        .get()
        .and_then(Option::as_ref)
        .filter(|t| !t.finished.load(Relaxed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Copy,
    Draw,
    Hdr,
    Paced,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    pub(crate) size: [u32; 2],
    pub(crate) format: i32,
    pub(crate) over: usize,
    pub(crate) layout: Layout,
    pub(crate) output: i32,
    pub(crate) hdr: bool,
    pub(crate) route: Route,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Input {
    frame: u64,
    source: Source,
    peak: Option<u8>,
}

impl Input {
    fn dark(self) -> Option<bool> {
        self.peak.map(super::capture::probe_dark)
    }
}

#[derive(Default)]
struct Progress {
    ticks: AtomicU64,
    posts: AtomicU64,
    repeats: AtomicU64,
    guest: AtomicU64,
    draws: AtomicU64,
    first_scene: AtomicU64,
    at_host: AtomicU64,
    completed: AtomicU64,
    title: AtomicU64,
    kept: AtomicU64,
    generated: AtomicU64,
    provider: AtomicU64,
    rejected: AtomicU64,
    holding: AtomicBool,
}

impl Progress {
    fn posted(&self, token: u64) {
        let count = if token == 0 {
            &self.posts
        } else {
            &self.repeats
        };
        count.fetch_add(1, Relaxed);
    }

    fn guest(&self, frame: u64, draws: u64, first_scene: bool) {
        self.guest.store(frame, Relaxed);
        self.draws.store(draws, Relaxed);
        if first_scene {
            self.first_scene.store(frame, Relaxed);
        }
    }

    fn presented(&self, by: By, accepted: bool) {
        if !accepted {
            self.rejected.fetch_add(1, Relaxed);
            return;
        }
        let count = match by {
            By::Title => &self.title,
            By::KeepAlive => &self.kept,
            By::Generated => &self.generated,
        };
        count.fetch_add(1, Relaxed);
        self.holding.store(by == By::KeepAlive, Relaxed);
    }

    fn milestones(&self) -> Milestones {
        Milestones {
            tick: self.ticks.load(Relaxed) != 0,
            post: self.posts.load(Relaxed) != 0,
            guest: self.guest.load(Relaxed) != 0,
            scene: self.first_scene.load(Relaxed) != 0,
            title: self.title.load(Relaxed) != 0,
            kept: self.kept.load(Relaxed) != 0,
            generated: self.generated.load(Relaxed) != 0 || self.provider.load(Relaxed) != 0,
            rejected: self.rejected.load(Relaxed) != 0,
            holding: self.holding.load(Relaxed),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Milestones {
    tick: bool,
    post: bool,
    guest: bool,
    scene: bool,
    title: bool,
    kept: bool,
    generated: bool,
    rejected: bool,
    holding: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Layers {
    curtain_drawn: bool,
    opaque: bool,
    panel: bool,
    layer_menu: bool,
}

#[derive(Default)]
struct Journal {
    lines: u32,
    source_changes: u32,
    previous: Option<(Milestones, Layers)>,
    last_source: Option<(Source, Option<bool>)>,
    sampled_dark: bool,
    sampled_signal: bool,
    next_ms: u64,
    spacing_ms: u64,
}

impl Journal {
    fn due(&mut self, ms: u64, stages: Milestones, layers: Layers, input: Option<Input>) -> bool {
        if self.lines >= MAX_LINES {
            return false;
        }
        let previous = self.previous.replace((stages, layers));
        if stages.scene && previous.is_none_or(|(s, _)| !s.scene) {
            self.sampled_dark = false;
            self.sampled_signal = false;
        }
        let mut transition = previous != Some((stages, layers));
        let changed = input.is_some_and(|new| {
            let dark = new.dark();
            if let Some(dark) = dark {
                let sampled = if dark {
                    &mut self.sampled_dark
                } else {
                    &mut self.sampled_signal
                };
                transition |= !*sampled;
                *sampled = true;
            }
            let key = (new.source, dark);
            self.last_source.replace(key) != Some(key)
        });
        if !transition && ms < self.next_ms {
            if !changed || self.source_changes >= MAX_SOURCE_CHANGES {
                return false;
            }
            self.source_changes += 1;
        } else {
            self.spacing_ms = if transition {
                1000
            } else {
                (2 * self.spacing_ms).min(30_000)
            };
            self.next_ms = ms + self.spacing_ms;
        }
        self.lines += 1;
        true
    }
}

struct Trace {
    start: Instant,
    finished: AtomicBool,
    progress: Progress,
    journal: Mutex<Journal>,
}

impl Trace {
    fn observe(&self, input: Option<Input>) {
        let Ok(mut journal) = self.journal.try_lock() else {
            return;
        };
        let ms = self.start.elapsed().as_millis() as u64;
        let p = &self.progress;
        let stages = p.milestones();
        let layers = Layers {
            curtain_drawn: crate::overlay::curtain::drawn(),
            opaque: crate::overlay::curtain::opaque(),
            panel: crate::overlay::corner_shown(),
            layer_menu: crate::overlay::menu_visible(),
        };
        if !journal.due(ms, stages, layers, input) {
            return;
        }
        let line = journal.lines;
        if line == MAX_LINES {
            self.finished.store(true, Relaxed);
        }
        drop(journal);
        tracing::info!(
            ms, line,
            ticks = p.ticks.load(Relaxed),
            posts = p.posts.load(Relaxed),
            repeats = p.repeats.load(Relaxed),
            begun = crate::submission::frame::current(),
            made = crate::pipeline::made_total(),
            pending = crate::pipeline::waited_for(),
            guest = p.guest.load(Relaxed),
            draws = p.draws.load(Relaxed),
            first_scene = p.first_scene.load(Relaxed),
            at_host = p.at_host.load(Relaxed),
            completed = p.completed.load(Relaxed),
            title = p.title.load(Relaxed),
            kept = p.kept.load(Relaxed),
            generated = p.generated.load(Relaxed),
            provider_extra = p.provider.load(Relaxed),
            rejected = p.rejected.load(Relaxed),
            holding = stages.holding,
            ?layers, ?input,
            source_dark = ?input.and_then(Input::dark),
            "dark entry: progress"
        );
    }
}

pub(crate) fn tick_finished() {
    if let Some(t) = active() {
        t.progress.ticks.fetch_add(1, Relaxed);
    }
}

pub(crate) fn posted(token: u64) {
    if let Some(t) = active() {
        t.progress.posted(token);
    }
}

pub(crate) fn guest(frame: u64, draws: u64, first_scene: bool) {
    if let Some(t) = active() {
        t.progress.guest(frame, draws, first_scene);
    }
}

pub(crate) fn presented(by: By, accepted: bool) {
    if let Some(t) = active() {
        t.progress.presented(by, accepted);
    }
}

pub(crate) fn provider_generated(n: u32) {
    if let Some(t) = active() {
        t.progress.provider.fetch_add(u64::from(n), Relaxed);
    }
}

pub(crate) fn at_host(frame: u64) {
    if let Some(t) = active() {
        t.progress.at_host.store(frame, Relaxed);
    }
}

pub(crate) fn input(frame: u64, source: impl FnOnce() -> Source, peak: Option<u8>) {
    if let Some(t) = active() {
        let input = Input {
            frame,
            source: source(),
            peak,
        };
        t.progress.completed.store(input.frame, Relaxed);
        t.observe(Some(input));
    }
}

pub(super) fn poll() {
    if let Some(t) = active() {
        t.observe(None);
    }
}
