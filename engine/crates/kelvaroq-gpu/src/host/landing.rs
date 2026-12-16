// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::behind_flights::{join_copy_ranges, join_ranges};
use super::card_copies::{CardPlan, RelayFetch};
use super::deferred::Step;
use super::fence_state;
use super::flights::{
    BATCH_RETIRED, Declared, Flight, LINE_MOVED, Landed, Late, Line, RELAY_MOVED, closed_in_line,
    count_retirable, in_air_changed, line, release, say_flights,
};
use super::objects::bury;
pub(super) mod priority;
use super::present::presents_landed;
use super::removal::last_notes;
use super::submit::{COPY_BACK, FINISHED, wait_card};

pub(super) mod declarations;
mod progress;

pub(super) static RELAY_STATS: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

pub(super) static LAND_STATS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

fn recycle_retired_lists() {
    frame_thread();
    let _priority = priority::enter_recycler();
    let reuse = crate::submission::recycling::enabled();
    let mut landed = Vec::new();
    loop {
        {
            let mut line = line();
            while line.landed.is_empty() {
                let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
                line = BATCH_RETIRED.wait(line).unwrap_or_else(|e| e.into_inner());
            }
            std::mem::swap(&mut landed, &mut line.landed);
        }
        let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Land);
        for Landed { at, lists, order, bench } in landed.drain(..) {
            crate::submission::list::recycle(lists, &order);
            if let Some(ticket) = bench {
                ticket.confirm();
            }
            LAND_STATS[1].fetch_max(at.elapsed().as_micros() as u64, Ordering::Relaxed);
        }
        if !reuse || landed.capacity() > super::flights::LATE_MOST {
            landed = Vec::new();
        }
    }
}

fn wake_guest_queues() {
    frame_thread();
    let _priority = priority::enter();
    loop {
        {
            let mut line = line();
            while !line.poke {
                let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
                line = LINE_MOVED.wait(line).unwrap_or_else(|e| e.into_inner());
            }
            line.poke = false;
        }
        let _zone = kelvaroq_tracy::zone!("queues looked at after a landing");
        crate::submission::queue::release_held(false, crate::submission::queue::Releaser::Helper);
    }
}

pub(super) fn late_threads() {
    static SPAWNED: std::sync::Once = std::sync::Once::new();
    SPAWNED.call_once(|| {
        fence_state::on();
        if let Err(e) = std::thread::Builder::new().name("kelvaroq-late-wait".into()).spawn(wake_guest_queues) {
            tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "submissions: no thread to look at what queues hold once flights land");
        }
        if let Err(e) = std::thread::Builder::new().name("kelvaroq-land".into()).spawn(recycle_retired_lists) {
            fail(format_args!("no thread to reset the lists of landed submissions: {e}"));
        }
        tracing::debug!(target: "kelvaroq_gpu::host", "submissions: sent to the card without a wait for each, landed by a thread of their own");
        if let Err(e) = std::thread::Builder::new().name("kelvaroq-relay".into()).spawn(relay_worker) {
            fail(format_args!("no thread to land submissions sent ahead: {e}"));
        }
    });
}

fn relay_worker() {
    frame_thread();
    let _priority = priority::enter();
    let Some(host) = host() else {
        return;
    };
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::mark_retire_thread();
    crate::memory::shadow::wide_behind();
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        fail(format_args!("no event for the thread that lands submissions sent ahead"));
    };
    let mut fetch: Option<RelayFetch> = None;
    let mut progress = progress::Progress::from_env();
    loop {
        let next = {
            let mut line = line();
            loop {
                if line.line.is_empty() {
                    if fence_state::lost() {
                        drop(line);
                        fence_state::stop("the relay, with nothing in flight");
                    }
                    let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::Idle, 0);
                    line = RELAY_MOVED.wait(line).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let fences: Vec<Option<(usize, u64)>> = line
                    .line
                    .iter()
                    .map(|l| match l {
                        Late::Run(flight) => Some((flight.queue, flight.fence)),
                        _ => None,
                    })
                    .collect();
                let completed = host.fences.each_ref().map(|f| host.completed(f));
                let n = if let Some(probe) = &mut progress {
                    match probe.check(host, &line, &fences, completed) {
                        progress::Decision::Retire(n) => n,
                        progress::Decision::Stopped => return,
                        progress::Decision::Lost => {
                            super::submit_check::sample(&line.line, completed, 0);
                            drop(line);
                            probe.report();
                        }
                    }
                } else {
                    let [Some(graphics), Some(compute)] = completed else {
                        super::submit_check::sample(&line.line, completed, 0);
                        drop(line);
                        fence_state::stop("the relay's look at the host queues");
                    };
                    count_retirable(&fences, [graphics, compute])
                };
                if let [Some(graphics), Some(compute)] = completed
                    && let Some(trace) = super::batch_lifetime::active()
                {
                    trace.observe([graphics, compute]);
                }
                super::submit_check::sample(&line.line, completed, n);
                if n == 0 {
                    break Err(fences[0].unwrap_or((crate::submission::queue::host_queues::GRAPHICS, 0)));
                }
                line.settling = true;
                let items: Vec<Late> = line.line.drain(..n).collect();
                line.in_hand = items
                    .iter()
                    .filter_map(|l| match l {
                        Late::Write(at, what, bytes, _) => Some((*at, *what, *bytes)),
                        _ => None,
                    })
                    .collect();
                break Ok(items);
            }
        };
        match next {
            Ok(items) => host.relay_land(items, &mut fetch),
            Err((queue, target)) => {
                let waiting = std::time::Instant::now();
                let waited = if let Some(probe) = &mut progress {
                    probe.wait(&host.fences[queue], target, event)
                } else {
                    unsafe {
                        host.fences[queue].SetEventOnCompletion(target, event).map(|()| {
                            wait_card(event, "the relay");
                        })
                    }
                };
                if waited.is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                RELAY_STATS[2].fetch_add(waiting.elapsed().as_micros() as u64, Ordering::Relaxed);
            }
        }
    }
}

fn retire_mirror_writes(back: &[Declared]) {
    let _zone = kelvaroq_tracy::zone!("relay: hand back what shaders wrote");
    let mut work: Vec<(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize)> = Vec::new();
    for (shadow, declared) in back {
        if shadow.carded() {
            continue;
        }
        let mut spans: Vec<(usize, usize)> = Vec::new();
        join_ranges(&mut spans, declared.iter().copied());
        for &(from, to) in &spans {
            shadow.relay_compared(from, to - from);
        }
        work.extend(spans.into_iter().map(|(from, to)| (shadow.clone(), from, to)));
    }
    if work.is_empty() {
        return;
    }
    #[cfg(feature = "diagnostics")]
    let scanning = std::time::Instant::now();
    let found = crate::memory::shadow::find_all(&work);
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(crate::diag::copy_counts::C::BackScanUs, scanning.elapsed().as_micros() as u64);
    let (mut now, mut title) = (Vec::new(), Vec::new());
    for ((shadow, from, to), found) in work.iter().zip(found) {
        let mut written = 0;
        for (at, n) in found {
            written += shadow.relay_merge(at, n, &mut now, &mut title);
        }
        COPY_BACK[1].fetch_add(written as u64, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::compared(*from, to - from, written);
        let _ = (from, to);
    }
}

pub(super) fn read_backs(list: &HostList) {
    #[cfg(feature = "diagnostics")]
    list.deferred().heap_constants.compare_at_retire();
    let texture_backs = std::mem::take(&mut list.deferred().texture_backs);
    if !texture_backs.is_empty() {
        crate::memory::copy_back::ran(texture_backs, list.given_up());
    }
    let readback_backs = std::mem::take(&mut list.deferred().readback_backs);
    if !readback_backs.is_empty() {
        crate::memory::copy_back::readbacks::land(readback_backs);
    }
    for rows in &list.deferred().backs {
        rows.deliver();
    }
}

pub(super) fn hand_back(back: &[Declared]) {
    let _zone = kelvaroq_tracy::zone!("hand back what shaders wrote");
    let mut work: Vec<(std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize)> = Vec::new();
    for (shadow, declared) in back {
        if shadow.carded() {
            continue;
        }
        let mut sorted = declared.clone();
        sorted.sort_unstable();
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for (from, to) in sorted {
            match spans.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => spans.push((from, to)),
            }
        }
        work.extend(spans.into_iter().map(|(from, to)| (shadow.clone(), from, to)));
    }
    #[cfg(feature = "diagnostics")]
    let scanning = std::time::Instant::now();
    let found = crate::memory::shadow::find_all(&work);
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(crate::diag::copy_counts::C::BackScanUs, scanning.elapsed().as_micros() as u64);
    for ((shadow, from, to), found) in work.iter().zip(found) {
        let written = shadow.copy_back_with(*from, to - from, found);
        COPY_BACK[1].fetch_add(written as u64, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::compared(*from, to - from, written);
    }
    for (shadow, declared) in back {
        shadow.copy_back_done(declared);
    }
}

impl Host {
    fn relay_land(&self, items: Vec<Late>, fetch: &mut Option<RelayFetch>) {
        let _zone = kelvaroq_tracy::zone!("relay: land flights");
        let landing = std::time::Instant::now();
        let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::RelayLand);
        {
            let flights: Vec<&Flight> = items
                .iter()
                .filter_map(|l| match l {
                    Late::Run(flight) => Some(flight),
                    _ => None,
                })
                .collect();
            if !flights.is_empty() {
                if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
                    fence_state::reporting(&self.device);
                    say_flights(&flights, "landing at the removal", 3, true);
                    let runs: Vec<&HostList> = flights.iter().flat_map(|f| f.order.iter().map(|&i| f.lists[i].host())).collect();
                    fail(format_args!(
                        "host GPU device removed after {} submissions sent ahead of {} lists{}{}",
                        flights.len(),
                        runs.len(),
                        self.removal_data(&runs, mesh_trail::Scope::Flights(&flights)),
                        last_notes(&runs)
                    ));
                }
                let plans: Vec<&CardPlan> = flights.iter().filter_map(|f| f.card.as_ref()).collect();
                self.retire_vram_pieces(&plans, fetch);
                let mut back: Vec<Declared> = Vec::new();
                for flight in &flights {
                    for (shadow, ranges) in &flight.back {
                        match back.iter_mut().find(|(s, _)| std::sync::Arc::ptr_eq(s, shadow)) {
                            Some((_, all)) => {
                                for range in ranges {
                                    if !all.contains(range) {
                                        all.push(*range);
                                    }
                                }
                            }
                            None => back.push((shadow.clone(), ranges.clone())),
                        }
                    }
                }
                retire_mirror_writes(&back);
                for flight in &flights {
                    release(flight);
                    if super::mesh_lifetime::enabled(self) {
                        super::mesh_lifetime::landed(flight.queue, flight.fence);
                    }
                }
                COPY_BACK[0].fetch_add(landing.elapsed().as_micros() as u64, Ordering::Relaxed);
                RELAY_STATS[0].fetch_add(1, Ordering::Relaxed);
                RELAY_STATS[1].fetch_add(flights.len() as u64, Ordering::Relaxed);
            }
        }
        let mut last = 0;
        let mut landed = Vec::new();
        for item in items {
            match item {
                Late::Run(mut flight) => {
                    last = flight.number;
                    for (run, &i) in flight.order.iter().enumerate() {
                        crate::diag::card_time::retire_engine_lists(&mut flight.layers, run, flight.sent_at);
                        read_backs(flight.lists[i].host());
                        crate::diag::card_time::retire_guest_list(flight.queue, flight.lists[i].host(), flight.sent_at);
                    }
                    crate::diag::card_time::retire_engine_lists(&mut flight.layers, usize::MAX, flight.sent_at);
                    if let Some(card) = flight.card {
                        self.card_done(card);
                    }
                    if let Some(ticket) = &flight.bench {
                        ticket.relayed();
                    }
                    landed.push((flight.lists, flight.order, flight.bench));
                }
                Late::Write(at, what, bytes, _) => what.write(at as *mut u8, bytes),
                Late::Signal(fence, value) => crate::device::fence::set(fence.this(), value),
            }
        }
        if last > 0 {
            super::submit_check::landed(last, landed.len());
            FINISHED.store(last, Ordering::Release);
            presents_landed(last);
        }
        self.log_messages();
        {
            let mut line = line();
            let Line {
                line: items,
                written,
                by_copy,
                lists,
                settling,
                poke,
                landed: kept,
                in_hand,
                ..
            } = &mut *line;
            if !landed.is_empty() {
                let at = std::time::Instant::now();
                kept.extend(landed.into_iter().map(|(lists, order, bench)| Landed {
                    at,
                    lists,
                    order,
                    bench,
                }));
                let waiting: usize = kept.iter().map(|batch| batch.lists.len()).sum();
                LAND_STATS[0].fetch_max(waiting as u64, Ordering::Relaxed);
            }
            in_hand.clear();
            written.clear();
            by_copy.clear();
            *lists = 0;
            let mut ranges = Vec::new();
            let mut copy_ranges = Vec::new();
            for item in items.iter() {
                if let Late::Run(flight) = item {
                    *lists += flight.order.len().max(1);
                    for (shadow, r) in &flight.back {
                        let owner = std::sync::Arc::as_ptr(shadow) as usize;
                        ranges.extend(r.iter().copied());
                        copy_ranges.extend(r.iter().map(|&(a, b)| (owner, a, b)));
                    }
                    ranges.extend(flight.backs.iter().copied());
                    copy_ranges.extend(flight.backs.iter().map(|&(a, b)| (0, a, b)));
                    for (owner, a, b) in closed_in_line(&flight.closed) {
                        ranges.push((a, b));
                        copy_ranges.push((owner, a, b));
                    }
                }
            }
            join_ranges(written, ranges);
            join_copy_ranges(by_copy, copy_ranges);
            in_air_changed(written, by_copy);
            *settling = false;
            *poke = true;
        }
        LINE_MOVED.notify_all();
        BATCH_RETIRED.notify_all();
        if last > 0 {
            bury(last);
        }
        RELAY_STATS[4].fetch_add(landing.elapsed().as_micros() as u64, Ordering::Relaxed);
    }
}
