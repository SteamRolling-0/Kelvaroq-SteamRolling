// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Read,
    Inflate,
    Unpack,
    Write,
    Store,
}

#[derive(Clone, Copy)]
pub(super) enum Served {
    Plain,
    Decoded,
    Stored,
    Failed,
}

#[cfg(feature = "diagnostics")]
pub(super) use on::*;

#[cfg(not(feature = "diagnostics"))]
pub(super) use off::*;

#[cfg(not(feature = "diagnostics"))]
mod off {
    use super::{Phase, Served};

    #[derive(Clone, Copy)]
    pub(crate) struct SubmitTime;

    impl SubmitTime {
        pub(crate) fn now() -> SubmitTime {
            SubmitTime
        }
    }

    pub(crate) fn timed<T>(_: Phase, f: impl FnOnce() -> T) -> T {
        f()
    }
    pub(crate) fn started(_: SubmitTime) {}
    pub(crate) fn finished(_: &super::super::Request, _: Served) {}
    pub(crate) fn record_status_delay(_: SubmitTime) {}
    pub(crate) fn depth(_: usize) {}
    pub(crate) fn refused() {}
}

#[cfg(feature = "diagnostics")]
mod on {
    use std::cell::Cell;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::time::Instant;

    use super::super::{OPT_BCPACK, OPT_MEMORY_SOURCE, OPT_ZLIB, Request, store};
    use super::{Phase, Served};

    #[derive(Clone, Copy)]
    pub(crate) struct SubmitTime(Instant);

    impl SubmitTime {
        pub(crate) fn now() -> SubmitTime {
            SubmitTime(Instant::now())
        }
    }

    const PHASES: usize = 5;
    const SERVED: usize = 3;
    const KINDS: usize = 34;
    const SIZES: usize = 8;

    static KIND_COUNT: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
    static BYTES: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];
    static SIZE_BUCKETS: [AtomicU64; SIZES] = [const { AtomicU64::new(0) }; SIZES];
    static SOURCES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    static FAILED: AtomicU64 = AtomicU64::new(0);
    static PATH_COUNT: [AtomicU64; SERVED] = [const { AtomicU64::new(0) }; SERVED];
    static PATH_BYTES: [AtomicU64; SERVED] = [const { AtomicU64::new(0) }; SERVED];
    static PATH_PHASE_NS: [[AtomicU64; PHASES]; SERVED] =
        [const { [const { AtomicU64::new(0) }; PHASES] }; SERVED];
    static REFUSED: AtomicU64 = AtomicU64::new(0);
    static DEPTH: AtomicU64 = AtomicU64::new(0);
    static QUEUE_WAIT_US: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    static STATUS_DELAY_US: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

    thread_local! {
        static NOW: Cell<(Option<Phase>, Option<Instant>)> = const { Cell::new((None, None)) };
        static SPENT: Cell<[u64; PHASES]> = const { Cell::new([0; PHASES]) };
    }

    fn boundary(next: Option<Phase>) -> Option<Phase> {
        let now = Instant::now();
        let (phase, since) = NOW.get();
        if let (Some(phase), Some(since)) = (phase, since) {
            let mut spent = SPENT.get();
            spent[phase as usize] += now.duration_since(since).as_nanos() as u64;
            SPENT.set(spent);
        }
        NOW.set((next, Some(now)));
        phase
    }

    pub(crate) fn timed<T>(phase: Phase, f: impl FnOnce() -> T) -> T {
        let outer = boundary(Some(phase));
        let result = f();
        boundary(outer);
        result
    }

    pub(crate) fn started(queued: SubmitTime) {
        push(&QUEUE_WAIT_US, queued.0.elapsed().as_micros());
        SINCE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Instant::now);
    }

    fn push(list: &Mutex<Vec<u32>>, us: u128) {
        list.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(us.min(u128::from(u32::MAX)) as u32);
    }

    pub(crate) fn finished(request: &Request, served: Served) {
        boundary(None);
        let spent = SPENT.replace([0; PHASES]);
        let options = request.options;
        let bc = ((options & OPT_BCPACK) >> 1) as usize;
        let kind = match (options & OPT_ZLIB != 0, bc) {
            (false, 0) => 0,
            (true, 0) => 1,
            (false, bc) => 2 + bc,
            (true, bc) => 18 + bc,
        };
        let bytes = u64::from(request.destination_size);
        KIND_COUNT[kind].fetch_add(1, Relaxed);
        BYTES[kind].fetch_add(bytes, Relaxed);
        let size = (bytes.saturating_sub(1).max(1).ilog2().saturating_sub(10) as usize / 2).min(SIZES - 1);
        SIZE_BUCKETS[size].fetch_add(1, Relaxed);
        SOURCES[usize::from(options & OPT_MEMORY_SOURCE != 0)].fetch_add(1, Relaxed);
        let served = match served {
            Served::Plain => 0,
            Served::Decoded => 1,
            Served::Stored => 2,
            Served::Failed => {
                FAILED.fetch_add(1, Relaxed);
                return;
            }
        };
        PATH_COUNT[served].fetch_add(1, Relaxed);
        PATH_BYTES[served].fetch_add(bytes, Relaxed);
        for (sum, ns) in PATH_PHASE_NS[served].iter().zip(spent) {
            sum.fetch_add(ns, Relaxed);
        }
    }

    pub(crate) fn record_status_delay(submitted: SubmitTime) {
        push(&STATUS_DELAY_US, submitted.0.elapsed().as_micros());
    }

    pub(crate) fn depth(waiting: usize) {
        DEPTH.fetch_max(waiting as u64, Relaxed);
    }

    pub(crate) fn refused() {
        REFUSED.fetch_add(1, Relaxed);
    }

    fn take(a: &AtomicU64) -> u64 {
        a.swap(0, Relaxed)
    }

    fn mb(bytes: u64) -> f64 {
        bytes as f64 / 1e6
    }

    fn spread(list: &Mutex<Vec<u32>>) -> String {
        let mut us = std::mem::take(&mut *list.lock().unwrap_or_else(|e| e.into_inner()));
        if us.is_empty() {
            return "none".into();
        }
        us.sort_unstable();
        let at = |q: f64| f64::from(us[((us.len() - 1) as f64 * q) as usize]) / 1e3;
        format!(
            "median {:.2} ms, 99% {:.1}, worst {:.1} ({})",
            at(0.5),
            at(0.99),
            at(1.0),
            us.len()
        )
    }

    pub(crate) fn report() {
        let mut interval = SINCE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(since) = interval.take() else {
            return;
        };
        let requests: [u64; KINDS] = std::array::from_fn(|k| take(&KIND_COUNT[k]));
        if requests.iter().sum::<u64>() > 0 {
            *interval = Some(Instant::now());
        }
        drop(interval);
        let seconds = since.elapsed().as_secs_f64();
        let bytes: [u64; KINDS] = std::array::from_fn(|k| take(&BYTES[k]));
        let name = |k: usize| match k {
            0 => "plain".to_string(),
            1 => "zlib".to_string(),
            2..18 => format!("BC{}", k - 2),
            _ => format!("zlib+BC{}", k - 18),
        };
        let kinds: Vec<String> = (0..KINDS)
            .filter(|&k| requests[k] > 0)
            .map(|k| format!("{} {} ({:.1} MB)", name(k), requests[k], mb(bytes[k])))
            .collect();
        let sources = SOURCES.each_ref().map(take);
        tracing::debug!(
            "dstorage requests, last {seconds:.1} s: {} ({:.1} MB of destination; file sources {}, memory {}), \
             failed {}; by kind: {}",
            requests.iter().sum::<u64>(),
            mb(bytes.iter().sum()),
            sources[0],
            sources[1],
            take(&FAILED),
            kinds.join(", ")
        );
        let sizes = SIZE_BUCKETS.each_ref().map(take);
        tracing::debug!(
            "dstorage destination sizes: to 4 KiB {}, 4-16 KiB {}, 16-64 KiB {}, 64-256 KiB {}, 256 KiB-1 MiB {}, \
             1-4 MiB {}, 4-16 MiB {}, over 16 MiB {}",
            sizes[0], sizes[1], sizes[2], sizes[3], sizes[4], sizes[5], sizes[6], sizes[7]
        );
        let mut busy = 0;
        let served: Vec<String> = ["plain", "decoded", "from the store"]
            .iter()
            .enumerate()
            .map(|(s, what)| {
                let n = take(&PATH_COUNT[s]);
                let b = take(&PATH_BYTES[s]);
                let ns = PATH_PHASE_NS[s].each_ref().map(take);
                busy += ns.iter().sum::<u64>();
                let per = |p: usize| ns[p] as f64 / 1e6 / n.max(1) as f64;
                format!(
                    "{what} {n} ({:.1} MB): read {:.2}, inflate {:.2}, unpack {:.2}, write {:.2}, store {:.2} \
                     ({:.1} s in all)",
                    mb(b),
                    per(0),
                    per(1),
                    per(2),
                    per(3),
                    per(4),
                    ns.iter().sum::<u64>() as f64 / 1e9
                )
            })
            .collect();
        tracing::debug!(
            "dstorage time per request, ms by phase (workers busy on average {:.2}): {}",
            busy as f64 / 1e9 / seconds,
            served.join("; ")
        );
        let (waiting, running) = super::super::count_requests();
        tracing::debug!(
            "dstorage waits: in the queue {}; Submit to status entry {}; queue now {waiting} waiting, {running} \
             running, most waiting after a Submit {}; staging refusals {}",
            spread(&QUEUE_WAIT_US),
            spread(&STATUS_DELAY_US),
            take(&DEPTH),
            take(&REFUSED)
        );
        store::report();
    }
}
