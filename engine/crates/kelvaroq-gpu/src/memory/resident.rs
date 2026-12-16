// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

static FIRST: AtomicI64 = AtomicI64::new(i64::MIN);

static MOVED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn moved_out() -> u64 {
    MOVED.load(Relaxed)
}

pub(crate) fn line() {
    let Some(host) = crate::host::host() else { return };
    let Some([own, shared]) = host.video_memory_groups() else { return };
    let mb = |b: i64| b / (1 << 20);
    let (budget, ours, pc) = (own[0] as i64, own[1] as i64, shared[1] as i64);
    let Some((total, used)) = crate::memory::ballast::card_memory() else {
        tracing::info!(
            "card memory: this process {} MB on the card by the system's count (budget {} MB), {} MB of the PC's for the \
             card; what lies on the card not known (no NVML)",
            mb(ours),
            mb(budget),
            mb(pc)
        );
        return;
    };
    let (total, used) = (total as i64, used as i64);
    let others = used - ours;
    let first = match FIRST.compare_exchange(i64::MIN, others, Relaxed, Relaxed) {
        Ok(_) => others,
        Err(first) => first,
    };
    let missing = (first - others).max(0);
    MOVED.store(missing as u64, Relaxed);
    tracing::info!(
        "card memory: on the card by NVML {} of {} MB for every program; this process {} MB by the system's count \
         (budget {} MB), {} MB of the PC's for the card; NVML's less the process's {} MB, {} MB at the first line: about \
         {} MB of this process counted on the card and not there (if the other programs hold what they held){}{}",
        mb(used),
        mb(total),
        mb(ours),
        mb(budget),
        mb(pc),
        mb(others),
        mb(first),
        mb(missing),
        if missing >= 128 << 20 { ": MOVED OUT, frames may be slow" } else { "" },
        ngx()
    );
}

fn ngx() -> String {
    if !crate::presentation::upscale::ngx_memory::on() {
        return String::new();
    }
    let [made, bytes, high, refused] = crate::presentation::upscale::ngx_memory::counts();
    let [alive, alive_bytes] = crate::presentation::upscale::ngx_memory::live();
    format!(
        "; NGX's resources made by the layer {made} ({} MB), {high} of them on the card at the high residency priority, \
         {refused} refused; held by NGX now {alive} ({} MB)",
        bytes >> 20,
        alive_bytes >> 20
    )
}
