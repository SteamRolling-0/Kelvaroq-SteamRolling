// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Background, CpuSet, Worker, affinity, background_mode, covers, default_cpu_set_ids,
    efficient_of, system_cpu_sets,
};

struct Candidates {
    allowed: Vec<u32>,
    efficient: Vec<u32>,
}

fn candidates(
    sets: &[CpuSet],
    mask: Option<usize>,
    defaults: Option<&[u32]>,
) -> Result<Candidates, &'static str> {
    if sets.is_empty() {
        return Err("CPU set table unavailable");
    }
    if sets.iter().any(|s| s.group != 0) {
        return Err("group-local mask cannot describe the topology");
    }
    let mask = mask.filter(|&m| m != 0).ok_or("process affinity unknown")?;
    let defaults = defaults.ok_or("process defaults unknown")?;
    let allowed = sets
        .iter()
        .filter(|s| s.allowed(mask, defaults))
        .map(|s| s.id)
        .collect();
    let efficient = efficient_of(sets, mask, defaults).unwrap_or_default();
    Ok(Candidates { allowed, efficient })
}

impl Candidates {
    fn preference(&self, mode: Background, worker: Worker) -> &[u32] {
        if covers(mode, worker) {
            &self.efficient
        } else {
            &[]
        }
    }
}

pub fn report_cpu_sets() {
    let sets = system_cpu_sets();
    let masks = affinity();
    let defaults = default_cpu_set_ids();
    let mode = background_mode();
    let topology: Vec<_> = sets
        .iter()
        .map(|s| (s.group, s.index, s.core, s.class, s.id, s.parked))
        .collect();
    tracing::info!(
        process_mask = ?masks.map(|(p, _)| format!("{p:#x}")),
        system_mask = ?masks.map(|(_, s)| format!("{s:#x}")),
        default_ids = ?defaults,
        background = ?mode,
        ?topology,
        "CPU sets at startup (group, logical index, core, efficiency class, id, parked)"
    );
    match candidates(&sets, masks.map(|(p, _)| p), defaults.as_deref()) {
        Ok(c) => tracing::info!(
            allowed_ids = ?c.allowed,
            background_pipeline_ids = ?c.preference(mode, Worker::Pipelines),
            storage_ids = ?c.preference(mode, Worker::Storage),
            "CPU sets within affinity and defaults, and worker preferences at startup"
        ),
        Err(reason) => tracing::info!(reason, "CPU set eligibility unknown"),
    }
}
