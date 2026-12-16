// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy)]
pub(crate) enum Vm {
    Watch,
    WatchFailed,
    Protect,
    Query,
    Read,
    Write,
    Map,
    Unmap,
    Split,
    SplitFailed,
    ReadInPlace,
}
#[cfg(feature = "diagnostics")]
const CALL_KIND_COUNT: usize = 11;
#[cfg(feature = "diagnostics")]
const CALL_KIND_LABELS: [&str; CALL_KIND_COUNT] = [
    "write watch",
    "write watch failing",
    "protect",
    "query",
    "read",
    "write",
    "map (runtime)",
    "unmap (runtime)",
    "placeholder split (runtime)",
    "placeholder split failing (runtime)",
    "read in place (no call)",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubmissionPhase {
    #[allow(dead_code)]
    Outside,
    Begin,
    AskOnce,
    Refresh,
    Snapshot,
    CardBefore,
    Card,
    Back,
    HeapPass,
    RelayWait,
    RelayLand,
    RefreshOne,
    RefreshSmall,
    RefreshWide,
    Steps,
    Declare,
}
#[cfg(feature = "diagnostics")]
const PHASE_COUNT: usize = 16;
#[cfg(feature = "diagnostics")]
const PHASE_LABELS: [&str; PHASE_COUNT] = [
    "outside submissions (all threads)",
    "submission: before preparing",
    "submission: one asking",
    "submission: refreshes and other steps",
    "submission: snapshots",
    "submission: card copies sent up",
    "submission: waiting for the card",
    "submission: copying back",
    "the pass over the heap's views (a recording thread)",
    "submission: waiting for the relay to land flights",
    "the relay thread landing flights",
    "submission: refreshes, of one copy before shader-written ranges of it are declared",
    "submission: refreshes, flushes of fewer than four copies",
    "submission: refreshes, flushes spread over threads",
    "submission: steps of ours, title buffer copies and fills on the CPU",
    "submission: shader-written ranges declared",
];

#[cfg(feature = "diagnostics")]
mod stats {
    use super::{CALL_KIND_COUNT, PHASE_COUNT};
    use kelvaroq_tracy::Counters;
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    pub(super) static CALLS_BY_PHASE_KIND: [[Counters<4>; CALL_KIND_COUNT]; PHASE_COUNT] =
        [const { [const { Counters::new() }; CALL_KIND_COUNT] }; PHASE_COUNT];
    pub(super) static PHASE_WALL_US: Counters<PHASE_COUNT> = Counters::new();
    pub(super) static SKIPPED_QUERIES: Counters<PHASE_COUNT> = Counters::new();
    pub(super) static REMAP_REPORTS: Counters<3> = Counters::new();
    pub(super) const MAPPING_NOTE_KINDS: usize = 6;
    pub(super) static MAPPING_NOTES: Counters<MAPPING_NOTE_KINDS> = Counters::new();
    pub(super) static CALLER_RETURN_ADDRESSES: [AtomicUsize; super::CALLERS] = [const { AtomicUsize::new(0) }; super::CALLERS];
    pub(super) static GUEST_IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
    pub(super) static CHANGES_BY_ORIGIN: [Counters<4>; super::CALLERS + 2] = [const { Counters::new() }; super::CALLERS + 2];
    pub(super) static ALIAS_RELEASES: Counters<2> = Counters::new();
    pub(super) static SLOWEST_CALL: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    thread_local! {
        pub(super) static NOW: std::cell::Cell<(u8, Option<std::time::Instant>)> = const { std::cell::Cell::new((0, None)) };
    }
}

#[inline]
pub(crate) fn timed<T>(f: impl FnOnce() -> T, kind: impl FnOnce(&T) -> Vm) -> T {
    #[cfg(feature = "diagnostics")]
    {
        use std::sync::atomic::Ordering::Relaxed;
        let started = std::time::Instant::now();
        let r = f();
        let us = started.elapsed().as_micros() as u64;
        let k = kind(&r) as usize;
        let phase = stats::NOW.with(|n| n.get().0) as usize;
        let c = &stats::CALLS_BY_PHASE_KIND[phase][k];
        c.add(0, 1);
        c.add(1, us);
        if us >= 1000 {
            c.add(2, 1);
            c.add(3, us);
        }
        if stats::SLOWEST_CALL[0].fetch_max(us, Relaxed) < us {
            stats::SLOWEST_CALL[1].store(k as u64, Relaxed);
        }
        r
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        let _ = kind;
        f()
    }
}

#[inline]
pub(crate) fn spared() {
    #[cfg(feature = "diagnostics")]
    {
        let phase = stats::NOW.with(|n| n.get().0) as usize;
        stats::SKIPPED_QUERIES.add(phase, 1);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn remapped(len: usize) -> impl Drop {
    struct BookkeepingTimer(std::time::Instant);
    impl Drop for BookkeepingTimer {
        fn drop(&mut self) {
            stats::REMAP_REPORTS.add(2, self.0.elapsed().as_micros() as u64);
        }
    }
    stats::REMAP_REPORTS.add(0, 1);
    stats::REMAP_REPORTS.add(1, len as u64);
    BookkeepingTimer(std::time::Instant::now())
}

#[cfg(feature = "diagnostics")]
pub(crate) fn count_mapping_note(what: usize, n: u64) {
    if what < stats::MAPPING_NOTE_KINDS {
        stats::MAPPING_NOTES.add(what, n);
    }
}

#[cfg(feature = "diagnostics")]
const CALLERS: usize = 4;

#[cfg(feature = "diagnostics")]
pub(crate) fn count_mapping_change(origin: crate::MappingOrigin, map: bool, pages: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let o = match origin {
        crate::MappingOrigin::Scatter => 0,
        crate::MappingOrigin::Title { at, image } => {
            stats::GUEST_IMAGE_BASE.store(image, Relaxed);
            let slot = (at != 0)
                .then(|| {
                    stats::CALLER_RETURN_ADDRESSES.iter().position(|c| match c.compare_exchange(0, at, Relaxed, Relaxed) {
                        Ok(_) => true,
                        Err(held) => held == at,
                    })
                })
                .flatten();
            1 + slot.unwrap_or(CALLERS)
        }
    };
    let c = &stats::CHANGES_BY_ORIGIN[o];
    let i = if map { 0 } else { 2 };
    c.add(i, 1);
    c.add(i + 1, pages);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn aliases_released(opened: usize) {
    stats::ALIAS_RELEASES.add(0, 1);
    stats::ALIAS_RELEASES.add(1, opened as u64);
}

#[cfg(feature = "diagnostics")]
pub(crate) fn guards_given_up(blocks: usize) {
    stats::ALIAS_RELEASES.add(0, blocks as u64);
}

pub(crate) struct PhaseGuard(#[cfg(feature = "diagnostics")] u8);

#[cfg(feature = "diagnostics")]
fn switch_phase(p: u8) -> u8 {
    let now = std::time::Instant::now();
    stats::NOW.with(|n| {
        let (was, since) = n.get();
        if let Some(since) = since
            && was != 0
        {
            stats::PHASE_WALL_US.add(was as usize, (now - since).as_micros() as u64);
        }
        n.set((p, Some(now)));
        was
    })
}

#[inline]
pub(crate) fn enter_phase(p: SubmissionPhase) -> PhaseGuard {
    #[cfg(feature = "diagnostics")]
    {
        PhaseGuard(switch_phase(p as u8))
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        let _ = p;
        PhaseGuard()
    }
}

#[inline]
pub(crate) fn set(p: SubmissionPhase) {
    #[cfg(feature = "diagnostics")]
    switch_phase(p as u8);
    #[cfg(not(feature = "diagnostics"))]
    let _ = p;
}

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        #[cfg(feature = "diagnostics")]
        switch_phase(self.0);
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn log_vm_calls(frames: f64) {
    #[cfg(feature = "diagnostics")]
    crate::memory::watch::calls::report(frames);
    use std::sync::atomic::Ordering::Relaxed;
    let per = |v: u64| v as f64 / frames;
    let mut all = [0u64; 4];
    for (p, name) in PHASE_LABELS.iter().enumerate() {
        let wall = stats::PHASE_WALL_US.take(p);
        let spared = stats::SKIPPED_QUERIES.take(p);
        let mut text = Vec::new();
        let mut inside = 0;
        for (k, kind) in CALL_KIND_LABELS.iter().enumerate() {
            let [n, us, slow, slow_us] = stats::CALLS_BY_PHASE_KIND[p][k].take_all();
            if n == 0 {
                continue;
            }
            inside += us;
            for (a, v) in all.iter_mut().zip([n, us, slow, slow_us]) {
                *a += v;
            }
            text.push(format!(
                "{kind} {:.0} calls {:.1} ms ({:.1} of a ms or more, {:.1} ms)",
                per(n),
                per(us) / 1e3,
                per(slow),
                per(slow_us) / 1e3
            ));
        }
        if spared > 0 {
            text.push(format!("write-watch askings spared as known views {:.0}", per(spared)));
        }
        if wall == 0 && text.is_empty() {
            continue;
        }
        tracing::debug!(
            "  memory-map calls per frame, {name}: {} {:.1} ms in the calls; {}",
            if p == 0 { "(no wall time counted),".to_owned() } else { format!("{:.1} ms on the submitting thread,", per(wall) / 1e3) },
            per(inside) / 1e3,
            if text.is_empty() { "none".to_owned() } else { text.join(", ") }
        );
    }
    let [views, bytes, us] = stats::REMAP_REPORTS.take_all();
    tracing::debug!(
        "  views mapped or unmapped by the runtime per frame: {:.0} ({:.1} MB), our bookkeeping in them {:.1} ms \
         (with \"changes of title memory's mapping\": views per change)",
        per(views),
        per(bytes) / 1e6,
        per(us) / 1e3
    );
    let [scatters, pages, runs, same, known, known_failed] = stats::MAPPING_NOTES.take_all();
    tracing::debug!(
        "  the runtime's mappings per frame: {:.0} scattered mappings of {:.0} pages in {:.0} runs of addresses that \
         follow one another (a run goes to the system as one change); {:.0} pages mapped where they were shown \
         already (left as they are)",
        per(scatters),
        per(pages),
        per(runs),
        per(same)
    );
    tracing::debug!(
        "  placeholder splits per frame: {:.0} not made because the range was known to be exactly one placeholder \
         (the view mapped with no split: one call, not two); {:.0} of those mappings failed all the same and were \
         split and mapped again (a wrong belief; expected near 0); the splits made are \"placeholder split \
         (runtime)\" above, \"failing\" where the range was one placeholder already or lay over several",
        per(known),
        per(known_failed)
    );
    let image = stats::GUEST_IMAGE_BASE.load(Relaxed);
    let callers = stats::CALLER_RETURN_ADDRESSES.each_ref().map(|c| c.load(Relaxed));
    for (o, c) in stats::CHANGES_BY_ORIGIN.iter().enumerate() {
        let [maps, mapped, clears, cleared] = c.take_all();
        if maps + clears == 0 {
            continue;
        }
        let from = match o {
            0 => "XMemMapPhysicalPages called by XMemMapPhysicalPagesScatter (one call per page)".to_owned(),
            _ => match callers.get(o - 1) {
                Some(&at) if image != 0 && at >= image => {
                    format!("XMemMapPhysicalPages called by the title, returning to title+{:#x}", at - image)
                }
                Some(&at) => format!("XMemMapPhysicalPages called by the title, returning to {at:#x}"),
                None => format!("XMemMapPhysicalPages called by the title from other places (past the first {CALLERS})"),
            },
        };
        tracing::debug!(
            "  changes of title memory's mapping per frame, from {from}: {:.0} calls mapping {:.0} pages, {:.0} calls \
             clearing {:.0} pages",
            per(maps),
            per(mapped),
            per(clears),
            per(cleared)
        );
    }
    let [released, opened] = stats::ALIAS_RELEASES.take_all();
    tracing::debug!(
        "  guards given up because the runtime remapped title memory (title_memory_remapped) per frame: {:.0} guarded \
         blocks whose aliases were released (release_aliases), {:.0} protection changes giving those aliases write \
         access back",
        per(released),
        per(opened)
    );
    let longest = stats::SLOWEST_CALL[0].swap(0, Relaxed);
    let kind = CALL_KIND_LABELS.get(stats::SLOWEST_CALL[1].load(Relaxed) as usize).copied().unwrap_or("?");
    tracing::debug!(
        "  memory-map calls per frame, all: {:.0} calls {:.1} ms, {:.1} of a ms or more ({:.1} ms); the longest {:.1} ms ({kind})",
        per(all[0]),
        per(all[1]) / 1e3,
        per(all[2]),
        per(all[3]) / 1e3,
        longest as f64 / 1e3
    );
}
