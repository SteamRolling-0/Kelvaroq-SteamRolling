// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;

use crate::memory::card_budget::pressure::{self, Warning};

pub(super) fn current() -> Option<Warning> {
    static LAUNCHER: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("KELVAROQ_PAGEFILE_LAUNCHER").is_none_or(|v| v != "0"));
    visible(pressure::warning(), *LAUNCHER)
}

fn visible(notice: Option<Warning>, launcher: bool) -> Option<Warning> {
    notice.filter(|kind| !launcher || *kind != Warning::CommitFull)
}
