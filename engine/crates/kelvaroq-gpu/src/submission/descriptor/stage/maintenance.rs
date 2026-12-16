// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::time::Instant;

fn enabled(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) fn sparse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled(std::env::var("KELVAROQ_STAGE_SPARSE").ok().as_deref()))
}

fn reclaim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| enabled(std::env::var("KELVAROQ_STAGE_RECLAIM").ok().as_deref()))
}

fn reporting() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_STAGE_SWEEP_STATS").is_some_and(|v| v == "1"))
}

const GROUP: usize = PAGE / u64::BITS as usize;

pub(super) struct Table {
    pub(super) pages: [OnceLock<Box<[Entry]>>; PAGES],
    pending: [AtomicU64; PAGES],
}

impl Table {
    pub(super) const fn new() -> Self {
        Self {
            pages: [const { OnceLock::new() }; PAGES],
            pending: [const { AtomicU64::new(0) }; PAGES],
        }
    }

    pub(super) fn entry(&self, i: u32) -> Option<&Entry> {
        let page = self
            .pages
            .get(i as usize / PAGE)?
            .get_or_init(|| (0..PAGE).map(|_| Entry::default()).collect());
        page.get(i as usize % PAGE)
    }

    pub(super) fn made(&self, i: u32) -> Option<&Entry> {
        self.pages
            .get(i as usize / PAGE)?
            .get()?
            .get(i as usize % PAGE)
    }

    pub(super) fn publish(&self, i: u32, e: &Entry, key: u64, now: u64, indexed: bool) -> u64 {
        e.used.store(now, Relaxed);
        let old = e.key.swap(key, AcqRel);
        if indexed {
            self.mark(i);
        }
        old
    }

    fn mark(&self, i: u32) {
        let i = i as usize;
        self.pending[i / PAGE].fetch_or(1 << (i % PAGE / GROUP), Release);
    }

    fn visit<const COUNT: bool>(
        &self,
        indexed: bool,
        mut keep: impl FnMut(u32, &Entry) -> bool,
    ) -> usize {
        let mut visited = 0;
        for (p, cell) in self.pages.iter().enumerate() {
            let Some(page) = cell.get() else { continue };
            if !indexed {
                for (n, e) in page.iter().enumerate() {
                    keep((p * PAGE + n) as u32, e);
                }
                if COUNT {
                    visited += PAGE;
                }
                continue;
            }
            let pending = &self.pending[p];
            if pending.load(Relaxed) == 0 {
                continue;
            }
            let mut work = pending.swap(0, AcqRel);
            let mut again = 0;
            while work != 0 {
                let group = work.trailing_zeros() as usize;
                work &= work - 1;
                let start = group * GROUP;
                for (n, e) in page[start..start + GROUP].iter().enumerate() {
                    if keep((p * PAGE + start + n) as u32, e) {
                        again |= 1 << group;
                    }
                }
                if COUNT {
                    visited += GROUP;
                }
            }
            if again != 0 {
                pending.fetch_or(again, Release);
            }
        }
        visited
    }
}

type Ranges = Mutex<Option<Ranged<u32, u32>>>;

fn keep_entry(i: u32, e: &Entry, now: u64, ranged: &Ranges, let_go: N) -> bool {
    let used = e.used.load(Relaxed);
    if used == 0 {
        return false;
    }
    let mut held = if super::publish_order() {
        if used + IDLE_FRAMES >= now && e.key.load(Acquire) != 0 {
            return true;
        }
        let Ok(held) = e.kept.try_lock() else {
            return true;
        };
        let key = e.key.load(Acquire);
        if key != 0 {
            if e.used.load(Relaxed) + IDLE_FRAMES >= now
                || e.key.compare_exchange(key, 0, AcqRel, Relaxed).is_err()
            {
                return true;
            }
            moved_now();
        }
        held
    } else {
        let key = e.key.load(Acquire);
        if key != 0 {
            if used + IDLE_FRAMES >= now || e.key.compare_exchange(key, 0, AcqRel, Relaxed).is_err() {
                return true;
            }
            moved_now();
        }
        let Ok(held) = e.kept.try_lock() else {
            return true;
        };
        held
    };
    if e.key.load(Acquire) != 0 {
        return true;
    }
    e.used.store(0, Relaxed);
    e.view.store(std::ptr::null_mut(), Release);
    if let Some(kept) = held.take() {
        count(let_go);
        retire(Ended::Kept(kept));
    }
    if let Some(ranged) = ranged.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        ranged.remove(i);
    }
    false
}

type Recorders = Mutex<Vec<Arc<Mutex<Mine>>>>;

#[derive(Default)]
struct Stocks {
    recorders: usize,
    departed: usize,
    returned: usize,
}

fn sweep_recorders(registry: &Recorders, frame: u64, recover: bool, heap: Option<&Heap>) -> Stocks {
    let mut departed = Vec::new();
    let active = {
        let mut all = registry.lock().unwrap_or_else(|e| e.into_inner());
        if recover && heap.is_some() {
            all.retain(|mine| {
                if Arc::strong_count(mine) == 1 {
                    departed.push(mine.clone());
                    false
                } else {
                    true
                }
            });
        }
        all.clone()
    };
    let mut stocks = Stocks {
        recorders: active.len(),
        departed: departed.len(),
        returned: 0,
    };
    for mine in active {
        let Ok(mut mine) = mine.try_lock() else {
            continue;
        };
        if frame >= mine.framed_in + 4 * SWEEP_FRAMES {
            mine.next_set(frame);
        }
    }
    for mine in departed {
        let mut mine = mine.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(heap) = heap {
            stocks.returned += mine.slots.len();
            heap.free
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .append(&mut mine.slots);
        }
    }
    stocks
}

#[derive(Default)]
struct Interval {
    passes: u64,
    elapsed_us: u64,
    peak_us: u64,
    visits: [usize; 2],
    shared: usize,
    stocks: Stocks,
}

static INTERVAL: Mutex<Option<Interval>> = Mutex::new(None);

impl Interval {
    fn record(&mut self, us: u64, visits: [usize; 2], shared: usize, stocks: Stocks) {
        self.passes += 1;
        self.elapsed_us += us;
        self.peak_us = self.peak_us.max(us);
        self.visits = visits;
        self.shared = shared;
        self.stocks.recorders = stocks.recorders;
        self.stocks.departed += stocks.departed;
        self.stocks.returned += stocks.returned;
    }
}

pub(crate) fn sweep_line() {
    if !reporting() {
        return;
    }
    let Some(s) = INTERVAL.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let [ordinary, placed] = s.visits;
    let Stocks {
        recorders,
        departed,
        returned,
    } = s.stocks;
    tracing::info!(
        sparse = sparse(),
        reclaim = reclaim(),
        passes = s.passes,
        elapsed_us = s.elapsed_us,
        peak_us = s.peak_us,
        ordinary,
        placed,
        shared = s.shared,
        recorders,
        departed,
        returned,
        "staged views: sweep totals and peak time, last table visits and recorder counts"
    );
}

pub(crate) fn sweep() {
    static SWEPT: AtomicU64 = AtomicU64::new(0);
    let frame = crate::submission::frame::current();
    let last = SWEPT.load(Relaxed);
    if frame < last + SWEEP_FRAMES
        || SWEPT
            .compare_exchange(last, frame, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    if reporting() {
        sweep_frame::<true>(frame);
    } else {
        sweep_frame::<false>(frame);
    }
}

fn sweep_frame<const COUNT: bool>(frame: u64) {
    let began = COUNT.then(Instant::now);
    let now = frame + 1;
    let visits = [
        (&TABLE, &RANGED, N::LetGo),
        (&PLACED_TABLE, &RANGED_ENTRIES, N::LetGoPlaced),
    ]
    .map(|(table, ranged, kind)| {
        table.visit::<COUNT>(sparse(), |i, e| keep_entry(i, e, now, ranged, kind))
    });
    let mut addresses = 0;
    for shared in &SHARED {
        let mut gone: Vec<Arc<Kept>> = Vec::new();
        let mut unindexed: Vec<Arc<Kept>> = Vec::new();
        if let Some(shared) = shared.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            if COUNT {
                addresses += shared.len();
            }
            let idle: Vec<u64> = shared
                .iter()
                .filter(|(_, view)| view.used.load(Relaxed) + IDLE_FRAMES < now)
                .map(|(key, _)| *key)
                .collect();
            gone.extend(idle.iter().filter_map(|key| shared.remove(key)));
            if gone.iter().any(|view| view.range.is_some())
                && let Some(ranged) = RANGED_PLACED
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_mut()
            {
                unindexed.extend(
                    gone.iter()
                        .filter(|view| view.range.is_some())
                        .filter_map(|view| ranged.remove(view.key)),
                );
            }
            count_n(N::LetGoPlaced, gone.len() as u64);
        }
        retire_all(gone.into_iter().map(Ended::Kept));
        drop(unindexed);
    }
    let recover = reclaim();
    let stocks = sweep_recorders(&MINES, frame, recover, if recover { heap() } else { None });
    if let Some(began) = began {
        let us = began.elapsed().as_micros() as u64;
        let mut held = INTERVAL.lock().unwrap_or_else(|e| e.into_inner());
        held.get_or_insert_default()
            .record(us, visits, addresses, stocks);
    }
}
