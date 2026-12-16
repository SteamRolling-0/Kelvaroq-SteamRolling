// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, OnceLock};

use kelvaroq_shader::emit::Vendor;

use super::Shader;

const LISTS_ON_NVIDIA: [&str; 2] = ["2f03a2df10503cef", "9991e29feaa26e3e"];

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_DIRECT_GUARDS").map_or(true, |v| v.trim() != "0"))
}

pub(in crate::pipeline) fn kept_on_lists(shaders: &[Arc<Shader>]) -> Option<Vec<Arc<Shader>>> {
    if !on() || !kelvaroq_shader::emit::direct_bindings() {
        return None;
    }
    let stages: Vec<(&str, &str, bool)> = shaders.iter().map(|s| (s.stage, s.hash.as_str(), s.fixed_rows)).collect();
    if !keeps_lists(&stages, super::translator::chosen().host_vendor()) {
        return None;
    }
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            ?shaders,
            "host pipeline: on this NVIDIA card the sun's shadow tile programs read their tables' constants through \
             the lists (KELVAROQ_DIRECT_GUARDS)"
        );
    });
    Some(shaders.iter().map(super::host::zero_word::variant).collect())
}

fn keeps_lists(stages: &[(&str, &str, bool)], vendor: Vendor) -> bool {
    vendor == Vendor::Nvidia
        && matches!(stages, [(stage, hash, fixed)] if *stage == "compute" && !*fixed && LISTS_ON_NVIDIA.contains(hash))
}
