// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{CUSTOM, DLSS, SPATIAL, TAKEN, TITLE_OWN_SCALE, own_asked, upscaler_of};
use std::sync::{OnceLock, atomic::Ordering::Relaxed};

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var("KELVAROQ_DLSS_QUALITY_LOD").ok().as_deref());
        tracing::info!(
            on,
            "samplers: DLSS Quality texture bias (KELVAROQ_DLSS_QUALITY_LOD)"
        );
        on
    })
}

fn requested(value: Option<&str>) -> bool {
    value.is_some_and(|s| s.trim() == "1")
}

pub(crate) fn sampler_bias() -> Option<f32> {
    if !enabled() || SPATIAL.load(Relaxed) || CUSTOM.load(Relaxed) || own_asked() {
        return None;
    }
    let active = TAKEN.load(Relaxed);
    for_mode(
        upscaler_of(active),
        active as u32,
        crate::presentation::upscale::rr::asked(),
    )
}

fn for_mode(upscaler: u32, scale: u32, reconstruction: bool) -> Option<f32> {
    (upscaler == DLSS && scale == TITLE_OWN_SCALE && !reconstruction)
        .then(|| f32::from_bits(scale).log2())
}
