// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;

use super::{Console, DLSS};

pub(super) const TAA: u32 = 6;

fn opted_in(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| opted_in(std::env::var("KELVAROQ_S_TITLE_AA").ok().as_deref()))
}

fn select(
    enabled: bool,
    console: Console,
    upscaler: u32,
    part: f32,
    title_part: f32,
    limited: bool,
    generating: bool,
) -> u32 {
    if enabled
        && console == Console::SeriesS
        && upscaler == DLSS
        && part == 1.0
        && title_part == 1.0
        && !limited
        && !generating
    {
        TAA
    } else {
        upscaler
    }
}

pub(super) fn requested(upscaler: u32) -> u32 {
    if upscaler != DLSS || super::NOT_USED.get().is_some() {
        return upscaler;
    }
    let enabled = enabled();
    select(
        enabled,
        crate::device::console::current(),
        upscaler,
        f32::from_bits(super::ASKED_SCALE.load(Relaxed)),
        super::title_own_scale(),
        enabled && super::dlaa_held(),
        enabled && (super::generating() || crate::presentation::framegen::dlssfg::requested()),
    )
}
