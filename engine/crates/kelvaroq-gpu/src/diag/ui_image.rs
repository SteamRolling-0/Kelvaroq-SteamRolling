use std::sync::{Mutex, OnceLock};

use kelvaroq_tracy::Counters;

use crate::submission::descriptor::View;

const CAPACITY: usize = 4096;
const NULL: usize = 0;
const DEFERRED: usize = 1;
const BOUND: usize = 2;
const RESOLVED: usize = 3;
const REPLACED: usize = 4;
const LOST: usize = 5;
const INSIDE: usize = 6;
const CLIPPED: usize = 7;
const OUTSIDE: usize = 8;
const EMPTY: usize = 9;
const AFTER_WAIT: usize = 10;
const TOTALS: usize = 11;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Slot {
    heap: u64,
    index: u32,
}

#[derive(Clone, Copy)]
struct Pending {
    slot: Slot,
    key: u64,
    waiting: bool,
}

struct Probe {
    pending: Box<[Mutex<Option<Pending>>]>,
    totals: Counters<TOTALS>,
}

impl Probe {
    fn new() -> Self {
        Self {
            pending: (0..CAPACITY).map(|_| Mutex::new(None)).collect(),
            totals: Counters::new(),
        }
    }

    fn entry(&self, slot: Slot) -> std::sync::MutexGuard<'_, Option<Pending>> {
        let at = (slot.index as usize ^ slot.heap as usize) % CAPACITY;
        self.pending[at].lock().unwrap_or_else(|e| e.into_inner())
    }

    fn forget(&self, slot: Slot) {
        let _ = self.entry(slot).take_if(|p| p.slot == slot);
    }

    fn written(&self, slot: Slot, key: u64, view: &View, waiting: bool, built: bool) {
        let texture = match view {
            View::Placed(false, resource, _) => matches!(resource[0], 2..=4),
            View::Shader(_, Some(desc)) => matches!(desc[1], 2..=10),
            View::Shader(_, None) => waiting || built,
            _ => false,
        };
        if !texture {
            self.forget(slot);
            return;
        }
        let mut entry = self.entry(slot);
        if !built {
            self.totals.add(NULL, 1);
            if waiting {
                self.totals.add(DEFERRED, 1);
            }
            if entry.is_some_and(|p| p.slot != slot) {
                self.totals.add(LOST, 1);
            }
            *entry = Some(Pending { slot, key, waiting });
            return;
        }
        self.totals.add(BOUND, 1);
        if let Some(previous) = *entry
            && previous.slot == slot
        {
            if previous.key == key {
                self.totals.add(RESOLVED, 1);
                if previous.waiting {
                    self.totals.add(AFTER_WAIT, 1);
                }
            } else {
                self.totals.add(REPLACED, 1);
            }
            *entry = None;
        }
    }

    fn planes(&self, [width, height]: [u32; 2], [x, y, w, h]: [u32; 4], count: u64) {
        let coverage = if w == 0 || h == 0 || width == 0 || height == 0 {
            EMPTY
        } else if x >= width || y >= height {
            OUTSIDE
        } else if w > width - x || h > height - y {
            CLIPPED
        } else {
            INSIDE
        };
        self.totals.add(coverage, count);
    }
}

fn configured(value: Option<&str>) -> Option<Probe> {
    (value == Some("1")).then(Probe::new)
}

fn probe() -> Option<&'static Probe> {
    static PROBE: OnceLock<Option<Probe>> = OnceLock::new();
    PROBE
        .get_or_init(|| configured(std::env::var("KELVAROQ_UI_IMAGE_DIAG").ok().as_deref()))
        .as_ref()
}

pub(crate) fn enabled() -> bool {
    probe().is_some()
}

pub(crate) fn forget(heap: u64, index: u32) {
    if let Some(probe) = probe() {
        probe.forget(Slot { heap, index });
    }
}

pub(crate) fn written(heap: u64, index: u32, key: u64, view: &View, waiting: bool, built: bool) {
    if let Some(probe) = probe() {
        probe.written(Slot { heap, index }, key, view, waiting, built);
    }
}

pub(crate) fn planes(buffers: [u32; 2], place: [u32; 4], count: u64) {
    if let Some(probe) = probe() {
        probe.planes(buffers, place, count);
    }
}

fn take(probe: Option<&Probe>) -> Option<[u64; TOTALS]> {
    let totals = probe?.totals.take_all();
    (totals != [0; TOTALS]).then_some(totals)
}

pub(crate) fn report() {
    if let Some(n) = take(probe()) {
        tracing::info!(
            null = n[NULL],
            deferred = n[DEFERRED],
            bound = n[BOUND],
            resolved = n[RESOLVED],
            after_wait = n[AFTER_WAIT],
            replaced = n[REPLACED],
            lost = n[LOST],
            inside = n[INSIDE],
            clipped = n[CLIPPED],
            outside = n[OUTSIDE],
            empty = n[EMPTY],
            "ui image"
        );
    }
}
