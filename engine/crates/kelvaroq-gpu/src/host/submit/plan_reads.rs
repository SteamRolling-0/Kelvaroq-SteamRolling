// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, OnceLock};

use crate::host::behind_flights::Planned;
use crate::memory::shadow::Shadow;

pub(in crate::host) fn planned_reads(
    planned: &Planned,
) -> impl Iterator<Item = (&Arc<Shadow>, usize, usize)> {
    let (one, pieces): (
        Option<(&Arc<Shadow>, usize, usize)>,
        &[(Arc<Shadow>, usize, usize)],
    ) = match planned {
        Planned::Copy(source, _, src, len, _) => (Some((source, *src, *src + *len)), &[]),
        Planned::Refresh(pieces) => (None, pieces),
        Planned::Wait(..) => (None, &[]),
    };
    one.into_iter()
        .chain(pieces.iter().map(|(w, a, b)| (w, *a, *b)))
}

pub(in crate::host) fn waits_by_list(
    waits: impl Iterator<Item = (usize, usize, usize)>,
    lists: usize,
) -> Option<Vec<Vec<(usize, usize)>>> {
    let mut by: Option<Vec<Vec<(usize, usize)>>> = None;
    for (list, from, to) in waits {
        if list >= lists {
            continue;
        }
        by.get_or_insert_with(|| vec![Vec::new(); lists])[list].push((from, to));
    }
    by
}

pub(in crate::host) fn one_pass() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PLAN_ONE_PASS").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "submission: the plan's reads and waits {} (KELVAROQ_PLAN_ONE_PASS)",
            if on { "are walked once, with no vector per step" } else { "take a vector per step and a scan per list" }
        );
        on
    })
}
