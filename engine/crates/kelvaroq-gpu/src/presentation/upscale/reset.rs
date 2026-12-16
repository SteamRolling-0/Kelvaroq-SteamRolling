// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::submission::slotfree::FRAMES_BEFORE_RETURN;

pub fn title_aa_guard() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_TITLE_AA_GUARD")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    })
}

const HELD_FRAMES: u64 = 120;

fn held_frames() -> u64 {
    static FRAMES: OnceLock<u64> = OnceLock::new();
    *FRAMES.get_or_init(|| {
        let frames = held_frames_of(std::env::var("KELVAROQ_RESET_HOLD_FRAMES").ok().as_deref());
        tracing::info!(
            frames,
            "upscaler: the targets the title lets go at a change's reset held this many frames \
             (KELVAROQ_RESET_HOLD_FRAMES, 0 holds none)"
        );
        frames
    })
}

fn held_frames_of(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(HELD_FRAMES, |n| n.min(1200))
}

fn held_cap(budget: Option<u64>) -> u64 {
    budget.map_or(1 << 30, |b| b / 4)
}

fn holds_more(held: u64, bytes: u64, budget: Option<u64>) -> bool {
    held.saturating_add(bytes) <= held_cap(budget)
}

fn within_hold(reset: u64, now: u64, frames: u64) -> bool {
    reset != 0 && now >= reset && now - reset < frames
}

fn arm(changed: bool, guarded: bool, render_hook: bool) -> bool {
    changed || (guarded && render_hook)
}

static RESET_FRAME: AtomicU64 = AtomicU64::new(0);

pub(super) fn begin(changed: bool, render_hook: bool) {
    let guarded = title_aa_guard();
    if arm(changed, guarded, render_hook) {
        let frame = crate::submission::frame::current().max(1);
        if held_frames() != 0 {
            RESET_FRAME.store(frame, Ordering::Release);
        }
        tracing::info!(frame, changed, guarded, "upscaler: renderer reset");
    }
}

pub(crate) fn guarding_buffers() -> bool {
    RESET_FRAME.load(Ordering::Acquire) != 0 && title_aa_guard()
}

type Resource = Box<dyn std::any::Any + Send>;

struct Held {
    resources: Vec<Resource>,
    bytes: u64,
    until: u64,
    pending: VecDeque<(u64, Resource)>,
}

impl Held {
    const fn new() -> Self {
        Self {
            resources: Vec::new(),
            bytes: 0,
            until: 0,
            pending: VecDeque::new(),
        }
    }

    fn keep<T: Send + 'static>(
        &mut self,
        object: T,
        bytes: u64,
        budget: Option<u64>,
        now: u64,
        guarded: bool,
    ) -> Result<(), T> {
        let submitted = now.saturating_add(FRAMES_BEFORE_RETURN);
        if holds_more(self.bytes, bytes, budget) {
            self.resources.push(Box::new(object));
            self.bytes += bytes;
            if guarded {
                self.until = self.until.max(submitted);
            }
        } else if guarded {
            self.pending.push_back((submitted, Box::new(object)));
        } else {
            return Err(object);
        }
        Ok(())
    }

    fn ready(&mut self, now: u64, active: bool) -> Vec<Resource> {
        let mut ready = Vec::new();
        if !active && now >= self.until && !self.resources.is_empty() {
            ready = std::mem::take(&mut self.resources);
            tracing::info!(
                resources = ready.len(),
                mb = self.bytes >> 20,
                "upscaler: retiring reset resources"
            );
            self.bytes = 0;
            self.until = 0;
        }
        while self.pending.front().is_some_and(|(at, _)| *at <= now) {
            if let Some((_, object)) = self.pending.pop_front() {
                ready.push(object);
            }
        }
        ready
    }
}

static HELD: Mutex<Held> = Mutex::new(Held::new());

pub(crate) fn hold<T: Send + 'static>(object: T, bytes: u64) -> Result<(), T> {
    let reset = RESET_FRAME.load(Ordering::Acquire);
    if reset == 0 {
        return Err(object);
    }
    let budget = crate::memory::card_budget::figures().map(|f| f.budget);
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let now = crate::submission::frame::current().max(1);
    if !within_hold(RESET_FRAME.load(Ordering::Acquire), now, held_frames()) {
        return Err(object);
    }
    held.keep(object, bytes, budget, now, title_aa_guard())
}

pub(crate) fn advance(now: u64) {
    if RESET_FRAME.load(Ordering::Acquire) == 0 {
        return;
    }
    let ready = {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let reset = RESET_FRAME.load(Ordering::Acquire);
        let active = within_hold(reset, now, held_frames());
        let ready = held.ready(now, active);
        if !active && now >= reset && held.resources.is_empty() && held.pending.is_empty() {
            let _ = RESET_FRAME.compare_exchange(reset, 0, Ordering::AcqRel, Ordering::Acquire);
        }
        ready
    };
    for object in ready {
        crate::host::retire(object);
    }
}
