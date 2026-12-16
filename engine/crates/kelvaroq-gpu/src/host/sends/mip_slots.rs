use std::sync::{Arc, OnceLock};
use std::time::Instant;

use crate::host::FastSet;
use crate::submission::descriptor::{host::By, remake};
use crate::textures::{events, mips};

const BURST: usize = 64;

pub(super) struct Options {
    pub(super) streamed: bool,
    pub(super) wide: bool,
    pub(super) timing: bool,
}

pub(super) fn options() -> &'static Options {
    static OPTIONS: OnceLock<Options> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        let on = |key| std::env::var_os(key).is_some_and(|v| v == "1");
        Options {
            streamed: on("KELVAROQ_MIP_STREAM_SENT"),
            wide: on("KELVAROQ_MIP_SLOT_BATCH"),
            timing: on("KELVAROQ_MIP_DRAIN_TIMING"),
        }
    })
}

pub(super) fn notify_loaded(skip_streamed: bool, change: Option<u64>) -> bool {
    !skip_streamed || change.is_none()
}

fn distinct(handles: impl Iterator<Item = u64>) -> bool {
    let mut seen = FastSet::default();
    for handle in handles {
        if !seen.insert(handle) {
            return false;
        }
    }
    true
}

fn rebuild_slots(slots: &[u64], write: impl Fn(u64) + Sync) {
    if slots.len() < BURST {
        slots.iter().copied().for_each(write);
        return;
    }
    let write = &write;
    let jobs = slots
        .chunks(slots.len().div_ceil(8).max(32))
        .map(|chunk| {
            Box::new(move || chunk.iter().copied().for_each(write)) as Box<dyn FnOnce() + Send + '_>
        })
        .collect();
    crate::memory::shadow::wide_scoped(jobs);
}

pub(super) fn rebuild(
    shows: Vec<(u64, Option<u64>, Arc<events::Hosted>)>,
    wide: bool,
) -> (usize, bool) {
    let handles = || shows.iter().map(|s| s.0);
    if wide && shows.len() >= BURST && distinct(handles()) {
        let slots = events::slots_for_handles(handles());
        mips::remade(slots.len() as u64);
        rebuild_slots(&slots, |slot| remake(slot, By::Drain));
        return (slots.len(), true);
    }
    let mut count = 0;
    for (handle, _, _) in shows {
        let slots = events::slots_showing(handle);
        count += slots.len();
        mips::remade(slots.len() as u64);
        for slot in slots {
            remake(slot, By::Drain);
        }
    }
    (count, false)
}

pub(super) fn elapsed(start: Option<Instant>) -> u64 {
    start.map_or(0, |t| t.elapsed().as_micros() as u64)
}

#[derive(Default)]
pub(super) struct Drain {
    pub(super) look: u64,
    pub(super) copied: u64,
    pub(super) before: u64,
    pub(super) switches: usize,
    pub(super) streamed: usize,
    pub(super) slots: usize,
    pub(super) batch: bool,
}

impl Drain {
    fn phases(&self, total: u64) -> Option<[u64; 4]> {
        if total < 2_000 && self.switches < BURST {
            return None;
        }
        if self.before == 0 && self.switches == 0 {
            return Some([total, 0, 0, 0]);
        }
        Some([
            self.look,
            self.copied - self.look,
            self.before - self.copied,
            total - self.before,
        ])
    }

    pub(super) fn report(&self, number: u64, start: Instant) {
        let total = elapsed(Some(start));
        if let Some([look, copy, switches, slots]) = self.phases(total) {
            tracing::info!(
                submission = number,
                frame = crate::submission::frame::current(),
                switches = self.switches,
                streamed = self.streamed,
                slots = self.slots,
                batch = self.batch,
                wide = self.batch && self.slots >= BURST,
                look_us = look,
                copy_us = copy,
                switch_us = switches,
                slots_us = slots,
                total_us = total,
                "mip drain"
            );
        }
    }
}
