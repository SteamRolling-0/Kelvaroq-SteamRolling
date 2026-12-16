// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    BOUND_AT_DISPATCH, Candidate, EARLY_MADE, EPOCH, LAST_GEOMETRY, LAST_MATRICES, Relaxed, SEEN,
    WATCH,
};

fn enabled() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var_os("KELVAROQ_RR_CAMERA_CUT").is_none_or(|v| v != "0")
    });
    *ON
}

pub(super) fn clear_history() {
    if enabled() {
        *LAST_GEOMETRY.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *LAST_MATRICES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct Cut {
    depth: usize,
    size: [u32; 2],
    frame: u64,
    epoch: u64,
    previous: u64,
}

impl Cut {
    fn accepts(&self, c: Candidate, bound: u64) -> bool {
        self.depth != 0
            && c.depth == self.depth
            && c.epoch == self.epoch
            && c.frame == self.frame
            && super::fresh(bound, self.previous)
            && !self.size.contains(&0)
            && c.size[0] >= self.size[0]
            && c.size[1] >= self.size[1]
    }
}

pub(in crate::presentation::upscale) fn cut(depth: usize, size: [u32; 2]) {
    if !enabled() || !WATCH.load(Relaxed) {
        return;
    }
    clear_history();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let cut = Cut {
        depth,
        size,
        frame: crate::submission::frame::current(),
        epoch: EPOCH.fetch_add(1, Relaxed),
        previous: BOUND_AT_DISPATCH.load(Relaxed),
    };
    seen.retain_mut(|s| {
        if !cut.accepts(s.candidate, s.bound) {
            return false;
        }
        s.candidate.epoch = cut.epoch.wrapping_add(1);
        true
    });
    let mut early = EARLY_MADE.lock().unwrap_or_else(|e| e.into_inner());
    if early
        .as_ref()
        .is_some_and(|e| e.render != size || !seen.iter().any(|s| s.bound == e.bound))
    {
        *early = None;
    }
}

pub(super) fn continuing(running: bool) -> bool {
    reuse(running, enabled(), || {
        LAST_MATRICES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    })
}

fn reuse(running: bool, guarded: bool, available: impl FnOnce() -> bool) -> bool {
    running && (!guarded || available())
}
