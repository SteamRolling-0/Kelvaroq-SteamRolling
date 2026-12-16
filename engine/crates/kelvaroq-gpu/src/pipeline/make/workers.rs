// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

pub(super) fn floor_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var("KELVAROQ_PIPELINE_MEMORY_FLOOR").ok().as_deref());
        tracing::info!(
            on,
            "host pipeline workers: under {FLOOR_LOW_MB} MB of available memory or of commit margin, those past the \
             least wait before taking a pipeline until both are at {FLOOR_RESUME_MB} MB again \
             (KELVAROQ_PIPELINE_MEMORY_FLOOR, =0 off)"
        );
        on
    })
}

pub(super) fn world_exit_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var("KELVAROQ_PIPELINE_WORLD_EXIT").ok().as_deref());
        tracing::info!(
            on,
            "host pipeline workers: past three quarters of the logical processors, they end once the title's render \
             phases are built (KELVAROQ_PIPELINE_WORLD_EXIT, =0 off)"
        );
        on
    })
}

pub(super) fn take_recheck_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = on_unless_zero(std::env::var("KELVAROQ_PIPELINE_TAKE_RECHECK").ok().as_deref());
        tracing::info!(
            on,
            "host pipeline workers: a worker woken for work checks again that it may work before it takes a \
             pipeline, and the commit margin's bound rises only {COMMIT_RISE_MB} MB past a worker's share \
             (KELVAROQ_PIPELINE_TAKE_RECHECK, =0 off)"
        );
        on
    })
}

fn on_unless_zero(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) const FLOOR_LOW_MB: u64 = 2048;
pub(super) const FLOOR_RESUME_MB: u64 = 3072;

pub(super) fn floor_holds(held: bool, available_mb: u64, margin_mb: u64) -> bool {
    let bar = if held { FLOOR_RESUME_MB } else { FLOOR_LOW_MB };
    available_mb < bar || margin_mb < bar
}

pub(super) const COMMIT_RISE_MB: u64 = 256;

pub(super) fn commit_bound(before: usize, plain: usize, margin_mb: u64, per_mb: u64) -> usize {
    if before == 0 || plain <= before {
        return plain;
    }
    let risen = usize::try_from(margin_mb.saturating_sub(COMMIT_RISE_MB) / per_mb.max(1)).unwrap_or(usize::MAX);
    risen.clamp(before, plain)
}

pub(super) fn under_floor(allowed: usize, most: usize) -> usize {
    allowed.min(2).min(most.max(1)).max(1)
}

pub(super) fn steady(logical: usize, most: usize) -> usize {
    (logical * 3 / 4).max(2).min(most.max(1))
}

pub(super) fn leaves(index: usize, steady: usize, in_world: bool) -> bool {
    in_world && index >= steady
}
