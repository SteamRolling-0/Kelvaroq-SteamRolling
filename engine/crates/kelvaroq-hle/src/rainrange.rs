// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use kelvaroq_game::hooks::RainVolumeHeights;

static PATCH_TABLE: OnceLock<&'static RainVolumeHeights> = OnceLock::new();
static SAVED_RANGE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub fn hooked(table: &'static RainVolumeHeights) {
    if PATCH_TABLE.set(table).is_ok() {
        #[cfg(feature = "diagnostics")]
        kelvaroq_gpu::on_report(count::report);
    }
}

/// # Safety
/// `phase` must point at the rain collision phase object, straight after its prepare step.
pub unsafe fn prepared(phase: usize) {
    let Some(table) = PATCH_TABLE.get() else { return };
    let pair = unsafe { ((phase + table.range_at) as *const [u32; 2]).read_unaligned() };
    SAVED_RANGE[0].store(pair[0], Relaxed);
    SAVED_RANGE[1].store(pair[1], Relaxed);
    #[cfg(feature = "diagnostics")]
    count::PHASE_OBJECT.store(phase, Relaxed);
}

pub fn read() -> usize {
    let range_at = PATCH_TABLE.get().map_or(0, |t| t.range_at);
    #[cfg(feature = "diagnostics")]
    count::read(range_at);
    (SAVED_RANGE.as_ptr() as usize).wrapping_sub(range_at)
}

#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

    pub(super) static PHASE_OBJECT: AtomicUsize = AtomicUsize::new(0);
    static CONVERSION_READS: AtomicU64 = AtomicU64::new(0);
    static STALE_READS: AtomicU64 = AtomicU64::new(0);

    pub(super) fn read(range_at: usize) {
        CONVERSION_READS.fetch_add(1, Relaxed);
        let phase = PHASE_OBJECT.load(Relaxed);
        if phase == 0 {
            return;
        }
        let live = unsafe { ((phase + range_at) as *const [u32; 2]).read_volatile() };
        let copy = [super::SAVED_RANGE[0].load(Relaxed), super::SAVED_RANGE[1].load(Relaxed)];
        STALE_READS.fetch_add(u64::from(live != copy), Relaxed);
    }

    pub(super) fn report() {
        let reads = CONVERSION_READS.swap(0, Relaxed);
        let moved = STALE_READS.swap(0, Relaxed);
        if reads == 0 {
            return;
        }
        tracing::debug!(
            "rain height range since the last report: read {reads} times by the height map's build from the copy \
             taken at the phase's prepare, {moved} of them after the phase's own range had moved on"
        );
    }
}
