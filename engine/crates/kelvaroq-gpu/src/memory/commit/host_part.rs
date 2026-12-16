// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

pub(crate) fn engine_heap_count_asked(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(crate) fn engine_heap_count_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| engine_heap_count_asked(std::env::var("KELVAROQ_ENGINE_HEAP_COUNT").ok().as_deref()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Figures {
    pub(crate) mimalloc: Option<(u64, u64)>,
    pub(crate) tuned: bool,
    pub(crate) engine_blocks: Option<u64>,
    pub(crate) kept: [u64; 4],
    pub(crate) pipelines: [u64; 3],
    pub(crate) ngx: [u64; 2],
    pub(crate) arena: u64,
}

fn now() -> Figures {
    Figures {
        mimalloc: crate::heap::mimalloc_commit(),
        tuned: crate::heap::mimalloc_tuned(),
        engine_blocks: crate::out_of_memory::engine_heap_bytes(),
        kept: crate::pipeline::kept(),
        pipelines: crate::pipeline::kept_pipelines(),
        ngx: crate::presentation::upscale::ngx_memory::live(),
        arena: crate::memory::pager::committed(),
    }
}

pub(crate) fn text(f: &Figures) -> String {
    let mb = |b: u64| b >> 20;
    let heap = match f.mimalloc {
        Some((now, peak)) => format!(
            "mimalloc ({} MB committed, {} MB at the most, {})",
            mb(now),
            mb(peak),
            if f.tuned { "tuned" } else { "untuned: KELVAROQ_MIMALLOC_TUNE=0" }
        ),
        None => "the system's heap".to_owned(),
    };
    let blocks = match f.engine_blocks {
        Some(b) => format!("{} MB handed out by its allocator, the title's heaps' among them", mb(b)),
        None => "their bytes not counted (KELVAROQ_ENGINE_HEAP_COUNT=1 counts them)".to_owned(),
    };
    let [containers, container_bytes, translations, code_bytes] = f.kept;
    let [for_draws, compute, released] = f.pipelines;
    format!(
        "commit: the host's part as the layer counts it, without a walk: the engine's blocks on {heap}, {blocks}; \
         shader containers {containers} ({} MB), translations {translations} ({} MB of host code); host pipelines \
         kept alive since the start {} ({for_draws} for draws, {compute} compute), made unasked and released \
         {released}; NGX's resources held now {} ({} MB, on the card); the streamed arena {} MB committed",
        mb(container_bytes),
        mb(code_bytes),
        for_draws + compute,
        f.ngx[0],
        mb(f.ngx[1]),
        mb(f.arena),
    )
}

pub(crate) fn line() {
    tracing::info!("{}", text(&now()));
}
