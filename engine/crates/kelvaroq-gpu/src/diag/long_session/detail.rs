use std::sync::OnceLock;
use std::time::Duration;

pub(crate) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var("KELVAROQ_LONGSESSION_FIX").ok().as_deref());
        tracing::info!(
            on,
            "long-session fix on by default (KELVAROQ_LONGSESSION_FIX=0 turns it off)"
        );
        on
    })
}

fn requested(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off")
    )
}

pub(super) fn due(last: &mut u64, age: Duration) -> bool {
    let interval = age.as_secs() / 600;
    if interval <= *last {
        return false;
    }
    *last = interval;
    true
}

pub(super) fn line(age: Duration) {
    use crate::{memory, pipeline, textures};

    let mips = textures::mips::session_counts();
    let pieces = memory::streamed::card_pieces::session_counts();
    let heaps = textures::heap::session_counts();
    let layouts = textures::events::layout_counts();
    let lanes = memory::fed_heap::lane_counts();
    let drops = memory::card_budget::totals()[memory::card_budget::KEPT_DROPPED];
    let shared = pipeline::shared_count();
    let [containers, container_bytes, translations, dxil_bytes] = pipeline::kept();
    let [_, _, compiling, queued] = pipeline::host_counts();
    tracing::info!(
        elapsed_s = age.as_secs(),
        frame = crate::submission::frame::current(),
        lanes = lanes.map(|v| v.0),
        lane_reuses = lanes.map(|v| v.1),
        layouts = layouts.map(|v| v.0),
        layout_evictions = layouts.map(|v| v.1),
        mip_entries = mips.map(|v| v.0),
        mip_kept = mips.map(|v| v.1),
        mip_kept_bytes = mips.map(|v| v.2),
        mip_drop_groups = mips.map(|v| v.3),
        mip_evictions = drops,
        texture_pieces = heaps.map(|v| v.0),
        texture_heaps = heaps.map(|v| v.1),
        geometry_pieces = pieces.map(|v| v.0),
        geometry_retiring = pieces.map(|v| v.1),
        geometry_copies = pieces.map(|v| v.2),
        pipelines = shared,
        compiling,
        queued,
        containers,
        container_bytes,
        translations,
        dxil_bytes,
        "long session: cache and queue sizes"
    );
}
