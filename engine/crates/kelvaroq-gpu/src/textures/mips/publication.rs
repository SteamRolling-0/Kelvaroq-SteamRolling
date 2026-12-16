// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

fn enabled() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var_os("KELVAROQ_MIP_PUBLISH_COMPLETE").is_none_or(|v| v != "0")
    });
    *ON
}

pub(super) fn keep(complete: bool, missing: usize) -> bool {
    missing > 0 && complete && enabled()
}

pub(super) fn baseline(target: u32, shown: Option<u32>, complete: bool, pending: bool) -> u32 {
    if pending || !complete || !enabled() {
        target
    } else {
        shown.unwrap_or(target)
    }
}
