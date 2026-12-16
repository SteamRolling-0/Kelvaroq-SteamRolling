// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::abi;

pub(super) fn accepted(result: i32) -> bool {
    state_taken(result, vram_warning_on())
}

pub(super) fn frame_error(constants: i32, tags: i32) -> Option<i32> {
    [constants, tags].into_iter().find(|&r| !accepted(r))
}

fn vram_warning_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        on_unless_zero(
            std::env::var("KELVAROQ_STREAMLINE_VRAM_WARNING")
                .ok()
                .as_deref(),
        )
    })
}

pub(super) fn retry_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on_unless_zero(std::env::var("KELVAROQ_STREAMLINE_RETRY").ok().as_deref()))
}

fn on_unless_zero(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) const RETRY_AFTER: Duration = Duration::from_secs(15);

pub(super) fn state_taken(result: i32, vram_warning: bool) -> bool {
    result == abi::OK || (vram_warning && result == abi::WARN_OUT_OF_VRAM)
}

pub(super) fn count_to_ask(
    count: u32,
    refused: Option<(u32, u32)>,
    since: Option<Instant>,
    now: Instant,
    retry: bool,
) -> u32 {
    match refused {
        Some((refused, 0)) if refused == count => {
            let due =
                retry && since.is_some_and(|at| now.saturating_duration_since(at) >= RETRY_AFTER);
            if due { count } else { 0 }
        }
        Some((refused, instead)) if refused == count => instead,
        _ => count,
    }
}
