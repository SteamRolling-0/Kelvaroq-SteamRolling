// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rule {
    Range,
    Slab,
    Larger,
}

pub(super) fn rule(top: bool, range: u64, need: u64, slab: bool) -> Rule {
    if need <= range {
        Rule::Range
    } else if !top && slab {
        Rule::Slab
    } else {
        Rule::Larger
    }
}

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_RT_BLAS_SLAB").ok().as_deref().map(str::trim) != Some("0");
        tracing::info!(
            on,
            "host ray tracing: {} (KELVAROQ_RT_BLAS_SLAB)",
            if on {
                "a bottom level larger on the host than the title's range is built in a slab range under its name"
            } else {
                "off, a structure larger on the host than the title's range is refused"
            }
        );
        on
    })
}

pub(super) static PLACED: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "diagnostics")]
pub(super) fn taken() -> u64 {
    PLACED.swap(0, std::sync::atomic::Ordering::Relaxed)
}
