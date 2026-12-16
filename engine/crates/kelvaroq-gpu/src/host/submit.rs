// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::behind_flights::{
    CARD_ORDER, FILL_LATE, PLANNED, Planned, blocked_by, join_copy_ranges, join_ranges,
    late_blocked, plan_card_order, recheck_plan, stale_under_flights, touches,
};
use super::card_copies::QUEUE_ORDER;
use super::clock::{stood, working};
use super::deferred::{Batch, Step};
use super::flights::{
    Flight, LATE_MOST, LATE_STATS, LINE_MOVED, Late, Line, RELAY_MOVED, SWEEP_SETTLE_MS, Sent,
    WHY_MOST, WHY_READ, WHY_STALE, closed_in_line, closed_ranges, flying, in_air_changed, line,
    relay_wait,
};
use super::landing::{declarations, hand_back, late_threads, read_backs};
use super::objects::bury;
use super::queue_order::{PreludeNotes, Touch};
use super::removal::{last_notes, submitting};
use crate::overlay::bench::drain;
#[cfg(feature = "diagnostics")]
use super::flights::{READ_SETTLES, ReadSettle, unfinished_flights};

mod preparation;
use preparation::Preparation;

pub(super) static STARTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub(super) static FINISHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn submissions() -> (u64, u64) {
    (STARTED.load(Ordering::Acquire), FINISHED.load(Ordering::Acquire))
}

fn forced_sweep(waited: std::time::Duration) {
    static FORCED: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
    let ms = waited.as_millis() as u64;
    let count = FORCED[0].fetch_add(1, Ordering::Relaxed) + 1;
    let longest = FORCED[1].fetch_max(ms, Ordering::Relaxed).max(ms);
    if ms >= FORCED_SWEEP_SAID_MS {
        tracing::info!(
            target: "kelvaroq_gpu::host",
            ms,
            count,
            longest_ms = longest,
            "submissions: the sweep drained the batches in flight (forced every {} s while the line never empties)",
            SWEEP_SETTLE_MS / 1000
        );
    }
}

const FORCED_SWEEP_SAID_MS: u64 = 20;

fn sweep() {
    tick();
    crate::submission::descriptor::stage::sweep();
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now < last + 1000
        || LAST
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_err()
    {
        return;
    }
    crate::pipeline::save_lists_soon();
    crate::memory::staging::sweep(now);
    crate::memory::shadow::let_go_idle();
}

pub(crate) fn finished() -> u64 {
    FINISHED.load(Ordering::Acquire)
}

pub(crate) fn started() -> u64 {
    STARTED.load(Ordering::Acquire)
}

pub(super) static SUBMISSION_US: [std::sync::atomic::AtomicU64; 2] =
    [std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0)];

pub(super) static COPY_BACK: [std::sync::atomic::AtomicU64; 2] =
    [std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0)];

#[cfg(feature = "diagnostics")]
pub(super) fn timing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_GPU_TIMING").is_some_and(|v| v != "0"))
}

#[cfg(feature = "diagnostics")]
pub(crate) fn timing_run() -> bool {
    timing()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prologue {
    Textures,
    ChecksAndOpenUses,
    OpenUses,
    BarrierChecks,
    SmallCopies,
    Readbacks,
    FedHeap,
}

fn prologue_steps(copies_first: bool) -> &'static [Prologue] {
    use Prologue::*;
    if copies_first {
        &[OpenUses, SmallCopies, FedHeap, Textures, BarrierChecks, SmallCopies, Readbacks, FedHeap]
    } else {
        &[Textures, ChecksAndOpenUses, SmallCopies, Readbacks, FedHeap]
    }
}

fn copies_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_COPIES_FIRST").is_none_or(|v| v != "0");
        tracing::info!(on, "submissions: copies sent before the texture events (KELVAROQ_COPIES_FIRST=0: after them)");
        on
    })
}

fn open_uses(runs: &[&HostList], check: bool) {
    #[cfg(not(feature = "diagnostics"))]
    let _ = check;
    let mut once = crate::memory::buffer_objects::SendOnce::new(crate::memory::buffer_objects::send_once());
    for l in runs.iter() {
        #[cfg(feature = "diagnostics")]
        if check {
            crate::submission::barriers::submitted(l);
        }
        let used = l.claim_open_uses();
        for object in used.iter().filter(|o| o.in_class()) {
            crate::memory::buffer_objects::lock_event(object);
            if !once.admit(std::sync::Arc::as_ptr(object) as usize, object.len) {
                continue;
            }
            if matches!(crate::memory::shadow::object_written(object), crate::memory::buffer_objects::Closed::Sent) {
                crate::memory::buffer_objects::sent_at_submission(object.len as u64);
            }
        }
        #[cfg(feature = "diagnostics")]
        if !used.is_empty() {
            crate::memory::buffer_objects::submitting(used);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::memory::buffer_objects::check::sweep();
}

struct GroupPlan<'a> {
    submitted: std::sync::MutexGuard<'a, [u64; 2]>,
    bounds: Vec<usize>,
    lots: Vec<early::Lot>,
    limited: bool,
}

impl Host {
    pub(crate) fn execute(&self, runs: &[&HostList]) {
        let _ = self.submit(runs, false, false, crate::submission::queue::host_queues::GRAPHICS, [0; 2], None);
    }

    pub(super) fn signal(&self, submitted: &mut [u64; 2], queue: usize) -> windows::core::Result<u64> {
        submitted[queue] += 1;
        let value = submitted[queue];
        super::issue::signal(&self.queues[queue], &self.fences[queue], value, "a host queue's fence could not be signalled")?;
        self.signalled[queue].store(value, Ordering::Release);
        Ok(value)
    }

    pub(super) fn execute_and_signal(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
        lists: &[Option<ID3D12CommandList>],
    ) -> windows::core::Result<u64> {
        if !lists.is_empty() || super::sends::held_pending() {
            crate::diag::card_time::record_send(self, queue);
            unsafe { self.execute_lists(queue, lists) };
        }
        #[cfg(feature = "diagnostics")]
        {
            let other = crate::submission::queue::host_queues::other(queue);
            let waited = self.waited.lock().unwrap_or_else(|e| e.into_inner())[queue];
            let done = unsafe { self.fences[other].GetCompletedValue() };
            crate::submission::queue::host_queues::sent(queue, self.signalled[other].load(Ordering::Acquire) > waited.max(done));
        }
        #[cfg(not(feature = "diagnostics"))]
        crate::submission::queue::host_queues::sent(queue, false);
        self.signal(submitted, queue)
    }

    fn send_groups(
        &self,
        submitted: &mut [u64; 2],
        queue: usize,
        lists: &[Option<ID3D12CommandList>],
        ends: &[usize],
    ) -> windows::core::Result<(Vec<u64>, u64)> {
        let mut marks = Vec::with_capacity(ends.len());
        let mut start = 0;
        for &end in ends {
            crate::diag::card_time::record_send(self, queue);
            unsafe { self.execute_lists(queue, &lists[start..end]) };
            marks.push(self.signal(submitted, queue)?);
            crate::submission::queue::host_queues::marked(queue);
            start = end;
        }
        let last = self.execute_and_signal(submitted, queue, &lists[start..])?;
        Ok((marks, last))
    }

    pub(crate) fn execute_late(&self, lists: Vec<crate::submission::list::Detached>, order: Vec<usize>, queue: usize, after: [u64; 2]) {
        drop(self.execute_late_in(lists, order, queue, after, None, None));
    }

    fn execute_late_in<'a>(
        &'a self,
        lists: Vec<crate::submission::list::Detached>,
        order: Vec<usize>,
        queue: usize,
        after: [u64; 2],
        held: Option<std::sync::MutexGuard<'a, [u64; 2]>>,
        seen: Option<&mut early::Seen>,
    ) -> Option<std::sync::MutexGuard<'a, [u64; 2]>> {
        if order.is_empty() {
            crate::submission::list::recycle(lists, &order);
            return held;
        }
        let _zones = crate::diag::submit_zones::enter_zone(crate::diag::submit_zones::SubmitZone::Join);
        late_threads();
        let sent = {
            let runs: Vec<&HostList> = order.iter().map(|&i| lists[i].host()).collect();
            self.submit(&runs, true, false, queue, after, held)
        };
        let Some((submitted, sent)) = sent else {
            crate::submission::list::recycle(lists, &order);
            return None;
        };
        super::mesh_lifetime::submitted(self, &sent, &lists, &order);
        if let Some(seen) = seen {
            seen.queue = sent.queue;
            seen.fence = sent.fence;
            seen.wrote.clear();
            join_ranges(
                &mut seen.wrote,
                sent.back
                    .iter()
                    .flat_map(|(_, ranges)| ranges.iter().copied())
                    .chain(sent.backs.iter().copied())
                    .chain(closed_in_line(&sent.closed).map(|(_, a, b)| (a, b)))
                    .chain(sent.writes.iter().map(|&(at, _, bytes, _)| (at, at.saturating_add(bytes)))),
            );
        }
        let most = {
            let mut line = line();
            let Line { line: items, written, by_copy, lists: flying, .. } = &mut *line;
            join_ranges(
                written,
                sent.back
                    .iter()
                    .flat_map(|(_, ranges)| ranges.iter().copied())
                    .chain(sent.backs.iter().copied())
                    .chain(closed_in_line(&sent.closed).map(|(_, a, b)| (a, b))),
            );
            join_copy_ranges(
                by_copy,
                sent.back
                    .iter()
                    .flat_map(|(shadow, ranges)| {
                        let owner = std::sync::Arc::as_ptr(shadow) as usize;
                        ranges.iter().map(move |&(a, b)| (owner, a, b))
                    })
                    .chain(sent.backs.iter().map(|&(a, b)| (0, a, b)))
                    .chain(closed_in_line(&sent.closed)),
            );
            in_air_changed(written, by_copy);
            *flying += order.len();
            super::submit_check::sent(sent.number, sent.queue, sent.fence, order.len());
            items.push(Late::Run(Flight {
                bench: drain::batch(),
                number: sent.number,
                queue: sent.queue,
                fence: sent.fence,
                lists,
                order,
                card: sent.card,
                back: sent.back,
                closed: sent.closed,
                backs: sent.backs,
                touch: sent.touch,
                layers: sent.layers,
                sent_at: sent.sent_at,
            }));
            items.extend(sent.writes.into_iter().map(|(at, what, bytes, mark)| Late::Write(at, what, bytes, mark)));
            *flying >= LATE_MOST
        };
        LATE_STATS[0].fetch_add(1, Ordering::Relaxed);
        RELAY_MOVED.notify_one();
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Most);
        if most {
            early::waited();
            relay_wait(WHY_MOST, |line| line.lists < LATE_MOST);
        } else {
            LINE_MOVED.notify_one();
        }
        Some(submitted)
    }

    pub(crate) fn send_in_groups(&self, lists: &[crate::device::object::This], queue: usize) -> bool {
        let mode = early::mode();
        if mode == early::Mode::Off || lists.len() < 2 {
            return false;
        }
        early::looked();
        if early::named_twice(lists) {
            early::refused(early::Why::Twice);
            return false;
        }
        let planned = {
            let hosts: Vec<Vec<&HostList>> = lists.iter().map(|&l| crate::submission::list::host_lists_of(l)).collect();
            self.plan_groups(&hosts, early::LEAST, queue)
        };
        let Some(plan) = planned else {
            return false;
        };
        if mode == early::Mode::Plan {
            return false;
        }
        self.send_planned(plan, queue, |a, b| {
            crate::submission::list::detach(&lists[a..b])
        });
        true
    }

    fn plan_groups<'a>(
        &'a self,
        hosts: &[Vec<&HostList>],
        least: u64,
        queue: usize,
    ) -> Option<GroupPlan<'a>> {
        let stride = super::arc::load::target(queue, hosts.iter().map(Vec::len))
            .filter(|_| early::mode() == early::Mode::Live);
        let weight: u64 = hosts.iter().flatten().map(|&h| early::weight(h)).sum();
        if weight < least && stride.is_none() {
            early::planned(std::time::Instant::now(), true, 0);
            return None;
        }
        let all: Vec<&HostList> = hosts.iter().flatten().copied().collect();
        Preparation::start(&all);
        let submitted = self.submitted.lock().unwrap_or_else(|e| e.into_inner());
        let started = std::time::Instant::now();
        let (written, by_copy) = {
            let line = line();
            (line.written.clone(), line.by_copy.clone())
        };
        let lots: Vec<early::Lot> = hosts.iter().map(|h| early::lot(h, (&written, &by_copy))).collect();
        let (mut bounds, missed) = early::cut(&lots, early::groups(), least, early::refused);
        let limited = stride.is_some_and(|step| {
            early::subdivide(&lots, &mut bounds, step, hosts.iter().map(Vec::len))
        });
        early::planned(started, false, missed);
        (bounds.len() > 2).then_some(GroupPlan {
            submitted,
            bounds,
            lots,
            limited,
        })
    }

    fn send_planned<'a>(
        &'a self,
        plan: GroupPlan<'a>,
        queue: usize,
        mut take: impl FnMut(usize, usize) -> (Vec<crate::submission::list::Detached>, Vec<usize>),
    ) -> Vec<(usize, u64)> {
        let GroupPlan {
            submitted,
            bounds,
            lots,
            limited,
        } = plan;
        let mut call = early::Call::begin();
        let mut held = Some(submitted);
        let mut groups = Vec::with_capacity(bounds.len() - 1);
        for (g, w) in bounds.windows(2).enumerate() {
            let (taken, order) = take(w[0], w[1]);
            let mut seen = early::Seen::default();
            held = self.execute_late_in(taken, order, queue, [0; 2], held, Some(&mut seen));
            if seen.fence > 0 {
                call.sent(g, &seen, &lots[w[1]..]);
                groups.push((seen.queue, seen.fence));
            }
        }
        drop(held);
        if limited && groups.len() > 1 {
            super::arc::load::limited(lots.len(), groups.len());
        }
        groups
    }

    pub(crate) fn run_own(&self, list: &ID3D12GraphicsCommandList, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        self.run_for_present(list, fence, value).map(drop)
    }

    pub(crate) fn run_for_present(
        &self,
        list: &ID3D12GraphicsCommandList,
        fence: &ID3D12Fence,
        value: u64,
    ) -> windows::core::Result<super::queue_lock::graphics::Turn> {
        super::issue::drain(super::issue::Why::Own);
        super::fence_state::send_gate("a frame generation list");
        let turn = super::queue_lock::graphics::Turn::begin();
        unsafe {
            let one = [Some(list.cast()?)];
            crate::host::queue_lock::serial(|| self.queues[crate::submission::queue::host_queues::GRAPHICS].ExecuteCommandLists(&one));
            self.queues[crate::submission::queue::host_queues::GRAPHICS].Signal(fence, value)?;
        }
        drain::signalled(drain::Queue::Graphics, fence, value);
        let graphics = crate::submission::queue::host_queues::GRAPHICS;
        if turn.held() {
            self.card_sent_now(graphics);
        } else {
            self.card_sent(graphics);
        }
        Ok(turn)
    }

    pub(crate) fn signal_own(&self, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        super::issue::drain(super::issue::Why::Own);
        if let Some(queue) = super::present_queue::swap_chain_queue() {
            return queue.signal(fence, value);
        }
        self.signal_graphics(fence, value)
    }

    pub(crate) fn signal_graphics(&self, fence: &ID3D12Fence, value: u64) -> windows::core::Result<()> {
        super::issue::drain(super::issue::Why::Own);
        unsafe { self.queues[crate::submission::queue::host_queues::GRAPHICS].Signal(fence, value) }
    }

    pub(super) fn graphics(&self) -> (&ID3D12CommandQueue, &ID3D12Fence) {
        let at = crate::submission::queue::host_queues::GRAPHICS;
        (&self.queues[at], &self.fences[at])
    }

    pub(super) fn execute_own(&self, list: &HostList) -> (u64, u64) {
        late_threads();
        let Some((submitted, sent)) = self.submit(&[list], true, true, crate::submission::queue::host_queues::GRAPHICS, [0; 2], None) else {
            return (0, 0);
        };
        let (number, behind) = (sent.number, sent.fence);
        {
            let mut line = line();
            let Line { line: items, written, by_copy, lists: flying, .. } = &mut *line;
            join_ranges(
                written,
                sent.back
                    .iter()
                    .flat_map(|(_, ranges)| ranges.iter().copied())
                    .chain(sent.backs.iter().copied())
                    .chain(closed_in_line(&sent.closed).map(|(_, a, b)| (a, b))),
            );
            join_copy_ranges(
                by_copy,
                sent.back
                    .iter()
                    .flat_map(|(shadow, ranges)| {
                        let owner = std::sync::Arc::as_ptr(shadow) as usize;
                        ranges.iter().map(move |&(a, b)| (owner, a, b))
                    })
                    .chain(sent.backs.iter().map(|&(a, b)| (0, a, b)))
                    .chain(closed_in_line(&sent.closed)),
            );
            in_air_changed(written, by_copy);
            *flying += 1;
            super::submit_check::sent(number, sent.queue, sent.fence, 0);
            items.push(Late::Run(Flight {
                bench: drain::batch(),
                number,
                queue: sent.queue,
                fence: sent.fence,
                lists: Vec::new(),
                order: Vec::new(),
                card: sent.card,
                back: sent.back,
                closed: sent.closed,
                backs: sent.backs,
                touch: sent.touch,
                layers: sent.layers,
                sent_at: sent.sent_at,
            }));
            items.extend(sent.writes.into_iter().map(|(at, what, bytes, mark)| Late::Write(at, what, bytes, mark)));
        }
        LATE_STATS[0].fetch_add(1, Ordering::Relaxed);
        LINE_MOVED.notify_one();
        RELAY_MOVED.notify_one();
        drop(submitted);
        (number, behind)
    }

    fn submit<'a>(
        &'a self,
        runs: &[&HostList],
        late: bool,
        own: bool,
        queue: usize,
        after: [u64; 2],
        held: Option<std::sync::MutexGuard<'a, [u64; 2]>>,
    ) -> Option<(std::sync::MutexGuard<'a, [u64; 2]>, Sent)> {
        let queue = if late { queue } else { crate::submission::queue::host_queues::GRAPHICS };
        let mut preparation = Preparation::start(runs);
        empty_list(&self.device);
        let _zones = crate::diag::submit_zones::open_submission_zone();
        #[cfg(feature = "diagnostics")]
        let called = std::time::Instant::now();
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::mark_submission_entry();
        let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::Begin);
        let mut submitted = match held {
            Some(held) => held,
            None => self.submitted.lock().unwrap_or_else(|e| e.into_inner()),
        };
        crate::submission::draw::heap_refresh_ahead(runs);
        let _calls = super::issue::Section::enter(
            preparation.threaded(late, own, queue),
            super::issue::Why::Submission,
        );
        let _retire = crate::submission::retire::submitting();
        #[cfg(feature = "diagnostics")]
        let locked = std::time::Instant::now();
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Plan);
        let was_working = working(true);
        submitting(1, runs.len());
        if late {
            plan_card_order(runs);
        } else {
            PLANNED.with(|p| p.borrow_mut().clear());
        }
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Blocked);
        if !late {
            self.settle(&mut submitted, WHY_SYNC);
        } else if let Some(why) = late_blocked(runs) {
            early::waited();
            if why == WHY_READ {
                #[cfg(feature = "diagnostics")]
                let read_settle = ReadSettle::begin(runs);
                relay_wait(why, |line| blocked_by(&line.written, &line.by_copy, runs, false).is_none());
                #[cfg(feature = "diagnostics")]
                read_settle.end();
            } else {
                self.settle(&mut submitted, why);
            }
        }
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Sweep);
        tick();
        let behind = late && flying();
        static LAST_SWEEP_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if !behind {
            sweep();
            LAST_SWEEP_MS.store(now_ms(), Ordering::Relaxed);
        } else if now_ms() > LAST_SWEEP_MS.load(Ordering::Relaxed) + SWEEP_SETTLE_MS {
            early::waited();
            let waiting = std::time::Instant::now();
            self.settle(&mut submitted, WHY_SYNC);
            forced_sweep(waiting.elapsed());
            #[cfg(feature = "diagnostics")]
            {
                READ_SETTLES[6].fetch_add(1, Ordering::Relaxed);
                READ_SETTLES[7].fetch_add(waiting.elapsed().as_micros() as u64, Ordering::Relaxed);
            }
            sweep();
            LAST_SWEEP_MS.store(now_ms(), Ordering::Relaxed);
        }
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Begin);
        let behind = late && flying();
        crate::submission::descriptor::make_waiting();
        crate::submission::slotfree::send();
        let this_submission = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
        if queue == crate::submission::queue::host_queues::GRAPHICS {
            self.order(crate::submission::queue::host_queues::GRAPHICS, after[crate::submission::queue::host_queues::COMPUTE], crate::submission::queue::host_queues::WHY_TITLE);
        }
        let floor = self.title_ordered(queue, after);
        crate::submission::queue::host_queues::submitted(queue);
        let setup = runs.iter().any(|r| r.repeat().syncs);
        for r in runs {
            let repeat = r.repeat();
            if repeat.again {
                crate::submission::queue::host_queues::repeated(queue, repeat.syncs, repeat.worked);
            }
        }
        if setup && queue == crate::submission::queue::host_queues::GRAPHICS {
            self.order(crate::submission::queue::host_queues::GRAPHICS, submitted[crate::submission::queue::host_queues::COMPUTE], crate::submission::queue::host_queues::WHY_SETUP);
        }
        self.object_send(this_submission);
        crate::memory::shadow::preparing(this_submission);
        let started = std::time::Instant::now();
        #[cfg(feature = "diagnostics")]
        let (lock, before) = ((locked - called).as_micros() as u64, (started - locked).as_micros() as u64);
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::add(crate::diag::copy_counts::C::Submissions, 1);
        let mut native_compute = Vec::new();
        let mut lists: Vec<Option<ID3D12CommandList>> = Vec::with_capacity(2 * runs.len());
        let mut firsts = Vec::with_capacity(runs.len());
        let mut batch = Batch::default();
        let mut settled = std::time::Duration::ZERO;
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::AskOnce);
        crate::diag::vm_calls::set(crate::diag::vm_calls::SubmissionPhase::AskOnce);
        {
            let mut spans: std::collections::HashMap<usize, (usize, usize)> = std::collections::HashMap::new();
            for list in runs {
                for step in &list.deferred().copies {
                    if let Step::Refresh(shadow, address, len, _) = step
                        && !shadow.unwatched()
                    {
                        let span = spans
                            .entry(std::sync::Arc::as_ptr(shadow) as usize)
                            .or_insert((*address, *address + *len));
                        *span = (span.0.min(*address), span.1.max(*address + *len));
                    }
                }
            }
            PLANNED.with(|p| {
                let one_pass = plan_reads::one_pass();
                for planned in p.borrow().values() {
                    let mut add = |shadow: &std::sync::Arc<crate::memory::shadow::Shadow>, a: usize, b: usize| {
                        if shadow.unwatched() {
                            return;
                        }
                        let span = spans.entry(std::sync::Arc::as_ptr(shadow) as usize).or_insert((a, b));
                        *span = (span.0.min(a), span.1.max(b));
                    };
                    if one_pass {
                        plan_reads::planned_reads(planned).for_each(|(shadow, a, b)| add(shadow, a, b));
                        continue;
                    }
                    let pieces: Vec<(&std::sync::Arc<crate::memory::shadow::Shadow>, usize, usize)> = match planned {
                        Planned::Copy(source, _, src, len, _) => vec![(source, *src, *src + *len)],
                        Planned::Refresh(pieces) => pieces.iter().map(|(w, a, b)| (w, *a, *b)).collect(),
                        Planned::Wait(..) => Vec::new(),
                    };
                    for (shadow, a, b) in pieces {
                        add(shadow, a, b);
                    }
                }
            });
            let ranges: Vec<(usize, usize)> = spans.into_values().collect();
            crate::memory::watch::ask_once(&ranges);
            if late && recheck_plan() && late_blocked(runs) == Some(WHY_READ) {
                early::waited();
                let settling = std::time::Instant::now();
                {
                    let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::RelayWait);
                    relay_wait(WHY_READ, |line| blocked_by(&line.written, &line.by_copy, runs, false).is_none());
                }
                let waited = settling.elapsed();
                CARD_ORDER[7].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
                settled += waited;
                crate::memory::watch::ask_once(&ranges);
            }
            if behind && stale_under_flights(runs) {
                early::waited();
                let settling = std::time::Instant::now();
                self.settle(&mut submitted, WHY_STALE);
                settled += settling.elapsed();
                crate::memory::watch::ask_once(&ranges);
            }
        }
        crate::diag::vm_calls::set(crate::diag::vm_calls::SubmissionPhase::Refresh);
        let mut noted = PreludeNotes::default();
        let mut pending_lists = Vec::new();
        let mut census = list_census::Census::default();
        let mut left_out = 0u64;
        let mut ends: Vec<usize> = Vec::new();
        let mut groups_of: Vec<usize> = Vec::with_capacity(runs.len());
        let waits_by_list = plan_reads::one_pass().then(|| {
            PLANNED.with(|p| {
                let waits = p.borrow();
                let waits = waits.values().filter_map(|v| match *v {
                    Planned::Wait(l, a, b) => Some((l, a, b)),
                    _ => None,
                });
                plan_reads::waits_by_list(waits, runs.len())
            })
        });
        for (i, list) in runs.iter().enumerate() {
            crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Steps);
            let scanned: Vec<(usize, usize)>;
            let waits: &[(usize, usize)] = match &waits_by_list {
                Some(by) => by.as_ref().map_or(&[][..], |by| &by[i][..]),
                None => {
                    scanned = PLANNED.with(|p| {
                        p.borrow().values().filter_map(|v| match v {
                            &Planned::Wait(l, a, b) if l == i => Some((a, b)),
                            _ => None,
                        }).collect()
                    });
                    &scanned
                }
            };
            if !waits.is_empty() {
                let met = |line: &Line| waits.iter().any(|&(a, b)| touches(&line.written, a, b));
                if met(&line()) {
                    early::waited();
                    let waiting = std::time::Instant::now();
                    {
                        let _phase = crate::diag::vm_calls::enter_phase(crate::diag::vm_calls::SubmissionPhase::RelayWait);
                        relay_wait(WHY_READ, |line| !met(line));
                    }
                    let waited = waiting.elapsed();
                    FILL_LATE[1].fetch_add(1, Ordering::Relaxed);
                    FILL_LATE[2].fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
                    crate::host::fill_way(crate::host::FILL_WAITED);
                    settled += waited;
                }
            }
            list.run_deferred(&mut batch);
            crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Preludes);
            firsts.push(lists.len());
            let repeat = list.repeat();
            if repeat.again
                && repeat.syncs
                && let Some(sync) = self.record_waits_again(this_submission)
            {
                lists.push(Some(sync));
            }
            crate::diag::card_time::place_engine_lists(i, queue);
            if list.released() {
                crate::submission::allocators::skipped();
                census.released();
            } else {
                #[cfg(feature = "diagnostics")]
                if list.untouched() {
                    crate::submission::allocators::sent_untouched();
                }
                let idle = if list_census::census_on() || list_census::skip_on() {
                    let facts = list.facts();
                    census.list(list_census::classify(facts));
                    list_census::skip_on() && list_census::is_idle(facts)
                } else {
                    false
                };
                if let Some(made) = self.guides_ahead(this_submission, list) {
                    lists.push(Some(made));
                }
                if let Some(ahead) = self.keep_ahead(this_submission, list) {
                    lists.push(Some(ahead));
                }
                list.layouts_submitted();
                crate::diag::gpu_markers::submitted(list.markers.list.load(Ordering::Relaxed), queue, this_submission);
                if idle {
                    list.join_recording();
                    left_out += 1;
                } else {
                    list.hair_trace.submitted(list, queue, this_submission, i);
                    if late && queue == crate::submission::queue::host_queues::COMPUTE
                        && let Some(candidate) = list.list.compute_list()
                    {
                        native_compute.push((lists.len(), candidate));
                    }
                    if crate::submission::record_workers::enabled() {
                        pending_lists.push((lists.len(), *list));
                        lists.push(None);
                    } else {
                        lists.push(Some(sent_for(&self.device, list)));
                    }
                }
            }
            groups_of.push(ends.len());
            if late && list.ends_at_write() {
                ends.push(lists.len());
            }
        }
        list_census::record(census, left_out);
        let declarations = declarations::prepare(runs);
        if !own {
            if let Some(behind) = crate::memory::copy_back::behind(self, runs, this_submission, &mut noted.moves) {
                lists.push(Some(behind));
            }
        }
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Flush);
        batch.flush();
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Snapshots);
        crate::memory::watch::ask_once_end();
        crate::diag::vm_calls::set(crate::diag::vm_calls::SubmissionPhase::Snapshot);
        {
            #[cfg(feature = "diagnostics")]
            let snapshots = std::time::Instant::now();
            crate::memory::shadow::take_snapshots();
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::SnapshotUs, snapshots.elapsed().as_micros() as u64);
        }
        crate::diag::vm_calls::set(crate::diag::vm_calls::SubmissionPhase::CardBefore);
        let flown = late;
        if flown && self.card_results_low() {
            early::waited();
            let settling = std::time::Instant::now();
            self.settle(&mut submitted, WHY_MOST);
            settled += settling.elapsed();
        }
        let gate_from = std::time::Instant::now();
        let pass_ended = preparation.before_uploads();
        settled += gate_from.elapsed();
        if pass_ended {
            crate::submission::descriptor::make_waiting();
        }
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::PiecesSend);
        self.pieces_send(this_submission);
        let _prologue = preparation.hold_prologue(self, queue);
        let mut readbacks = Vec::new();
        for &step in prologue_steps(copies_first()) {
            match step {
                Prologue::Textures => {
                    crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::TextureSend);
                    self.texture_send(this_submission);
                }
                Prologue::ChecksAndOpenUses => open_uses(runs, true),
                Prologue::OpenUses => open_uses(runs, false),
                Prologue::BarrierChecks =>
                {
                    #[cfg(feature = "diagnostics")]
                    for l in runs.iter() {
                        crate::submission::barriers::submitted(l);
                    }
                }
                Prologue::SmallCopies => {
                    crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::SmallSend);
                    if crate::memory::shadow::owned_sends_waiting() {
                        readbacks.extend(self.small_send_copies(this_submission));
                    }
                }
                Prologue::Readbacks => {
                    crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::SmallSend);
                    self.small_send_readbacks(this_submission, std::mem::take(&mut readbacks));
                }
                Prologue::FedHeap => {
                    if crate::memory::fed_heap::queued() {
                        crate::memory::fed_heap::send(self, this_submission);
                    }
                }
            }
        }
        crate::memory::sparse::send(self);
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::CardBefore);
        let card = self.card_before(runs, flown);
        if let Some(check) = card.as_ref().and_then(|c| c.check.clone()) {
            lists.push(Some(check));
        }
        let prologue_held = late && super::sends::held_pending();
        let sends_behind_call = if prologue_held {
            self.sends_made.swap(false, Ordering::Relaxed)
        } else {
            self.sends_signal(&mut submitted, late);
            false
        };
        if !pending_lists.is_empty() {
            let wait = std::time::Instant::now();
            if super::compute_queue::helps() && pending_lists.len() > 1 {
                let waiting: Vec<(usize, usize)> =
                    pending_lists.iter().enumerate().map(|(at, (_, list))| (at, list.waiting_commands())).collect();
                for at in super::compute_queue::longest_first(&waiting) {
                    pending_lists[at].1.help_recording();
                }
            }
            for (slot, list) in pending_lists {
                list.join_recording();
                lists[slot] = Some(sent_for(&self.device, list));
                if list.given_up() {
                    native_compute.retain(|(at, _)| *at != slot);
                }
            }
            crate::submission::record_workers::waited(wait);
        }
        #[cfg(feature = "diagnostics")]
        if let Some(frame) = crate::diag::capture::diffuse::traced_frame() {
            for (position, list) in runs.iter().enumerate() {
                tracing::info!(
                    frame, submission = this_submission, queue, position, list = list.id(),
                    dropped = list.given_up(), "diffuse trace: list order"
                );
            }
        }
        let prepared = std::time::Instant::now();
        if super::ahead::enabled() {
            super::ahead::prepared((prepared - started).saturating_sub(settled));
        }
        let touch = late.then(|| Box::new(Touch::of(runs, card.as_ref(), &noted, submitted[queue])));
        if let Some(t) = &touch {
            if queue == crate::submission::queue::host_queues::GRAPHICS {
                self.order_graphics_submission(t, floor);
            } else {
                self.order_compute_submission(t, after[crate::submission::queue::host_queues::GRAPHICS], floor, setup);
            }
        }
        if late {
            crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Execute);
            let signalled = crate::diag::submit_zones::time_engine_call(|| {
                let _order = (queue == crate::submission::queue::host_queues::COMPUTE).then(|| {
                    let order = QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
                    self.behind_fetch();
                    order
                });
                ends.retain(|&end| end < lists.len());
                self.behind_copies(queue);
                super::compute_queue::select_groups(&mut lists, &ends, &native_compute);
                self.send_groups(&mut submitted, queue, &lists, &ends)
            });
            early::on_queue();
            self.card_sent(queue);
            crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::After);
            let (marks, fence) = match signalled {
                Ok(sent) => sent,
                Err(e) => fail(format_args!("a submission sent ahead could not be followed by a signal ({e})")),
            };
            if let Some(trace) = super::batch_lifetime::active() {
                trace.sent(
                    self,
                    this_submission,
                    queue,
                    runs,
                    &lists,
                    [marks.first().copied().unwrap_or(fence), fence],
                );
            }
            if sends_behind_call {
                self.sends_at.store(marks.first().copied().unwrap_or(fence), Ordering::Release);
            }
            let back = declarations::collect(runs, declarations);
            let closed = closed_ranges(runs);
            let backs: Vec<(usize, usize)> = runs
                .iter()
                .flat_map(|l| {
                    l.deferred()
                        .backs
                        .iter()
                        .filter_map(super::read_back_ring::Rows::title_range)
                        .collect::<Vec<_>>()
                })
                .collect();
            let writes = runs
                .iter()
                .zip(&groups_of)
                .flat_map(|(l, &group)| {
                    let mark = marks.get(group).copied().unwrap_or(fence);
                    l.deferred().writes.iter().map(|&(at, what, bytes)| (at, what, bytes, mark)).collect::<Vec<_>>()
                })
                .collect();
            SUBMISSION_US[0].fetch_add((prepared - started).saturating_sub(settled).as_micros() as u64, Ordering::Relaxed);
            submitting(0, 0);
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::mark_submission_exit(lock, before);
            let sent = Sent {
                number: this_submission,
                queue,
                fence,
                card,
                back,
                closed,
                backs,
                writes,
                touch,
                layers: crate::diag::card_time::take_engine_lists(runs.len(), queue),
                sent_at: crate::diag::card_time::take_send_record(),
            };
            working(was_working);
            return Some((submitted, sent));
        }
        #[cfg(feature = "diagnostics")]
        let groups: Vec<&[Option<ID3D12CommandList>]> = if timing() {
            firsts
                .iter()
                .zip(firsts.iter().skip(1).chain([&lists.len()]))
                .map(|(&a, &b)| &lists[a..b])
                .collect()
        } else {
            vec![&lists[..]]
        };
        #[cfg(not(feature = "diagnostics"))]
        let groups = [&lists[..]];
        crate::diag::submit_zones::to(crate::diag::submit_zones::SubmitZone::Sync);
        submitting(2, runs.len());
        crate::diag::vm_calls::set(crate::diag::vm_calls::SubmissionPhase::Card);
        self.behind_copies(crate::submission::queue::host_queues::GRAPHICS);
        for (i, group) in groups.iter().enumerate() {
            let _zone = kelvaroq_tracy::zone!("synchronous submission: run and wait");
            let started = std::time::Instant::now();
            unsafe {
                let waited = self.execute_and_signal(&mut submitted, crate::submission::queue::host_queues::GRAPHICS, group).and_then(|value| {
                    if let Some(trace) = super::batch_lifetime::active() {
                        let recorded = if groups.len() > 1 { &runs[i..=i] } else { runs };
                        trace.sent(self, this_submission, queue, recorded, group, [value; 2]);
                    }
                    self.card_sent(crate::submission::queue::host_queues::GRAPHICS);
                    self.fences[crate::submission::queue::host_queues::GRAPHICS].SetEventOnCompletion(value, self.event)
                });
                match waited {
                    Ok(()) => {
                        working(false);
                        #[cfg(feature = "diagnostics")]
                        let _waiting = crate::diag::submit_zones::enter_inner_zone(crate::diag::submit_zones::Kind::Landings);
                        #[cfg(feature = "diagnostics")]
                        if WaitForSingleObject(self.event, 5000) == windows::Win32::Foundation::WAIT_TIMEOUT {
                            let held = if timing() { &runs[i..=i] } else { &runs[..] };
                            tracing::warn!(target: "kelvaroq_gpu::host", lists = held.len(), submission = this_submission, "host submission: not finished after 5 s; its lists follow");
                            for (n, run) in held.iter().enumerate() {
                                let pipelines = run.pipelines.lock().unwrap_or_else(|e| e.into_inner()).clone();
                                let notes = run.notes.lock().unwrap_or_else(|e| e.into_inner());
                                tracing::warn!(target: "kelvaroq_gpu::host", "  unfinished list {n}: {} commands, pipelines {pipelines:?}", notes.len());
                                for note in notes.iter().take(400) {
                                    tracing::warn!(target: "kelvaroq_gpu::host", "  unfinished list {n} command: {}", note.0.chars().take(6000).collect::<String>());
                                }
                            }
                            finish_slow_wait(self.event, "a host submission");
                            tracing::warn!(target: "kelvaroq_gpu::host", ms = started.elapsed().as_millis(), submission = this_submission, "host submission: finished after all");
                        }
                        #[cfg(not(feature = "diagnostics"))]
                        {
                            let _waiting = crate::diag::submit_zones::enter_inner_zone(crate::diag::submit_zones::Kind::Landings);
                            WaitForSingleObject(self.event, INFINITE);
                        }
                        stood(started);
                        working(true);
                    }
                    Err(e) => fail(format_args!("a synchronous submission could not be sent and waited for ({e})")),
                }
            }
            #[cfg(feature = "diagnostics")]
            if timing() {
                let frequency = unsafe { self.queues[crate::submission::queue::host_queues::GRAPHICS].GetTimestampFrequency() }.unwrap_or(1);
                let mut timed = 0.0;
                for (ms, op) in runs[i].slowest(frequency, usize::MAX) {
                    timed += ms;
                    crate::diag::copy_counts::record_command_time(&op, ms);
                }
                use crate::diag::copy_counts::C;
                let outside = (started.elapsed().as_secs_f64() * 1e3 - timed).max(0.0);
                crate::diag::copy_counts::add(C::TimedGroups, 1);
                crate::diag::copy_counts::add(if i == 0 { C::TimedOutsideFirstUs } else { C::TimedOutsideUs }, (outside * 1e3) as u64);
                let notes = runs[i].notes.lock().unwrap_or_else(|e| e.into_inner()).len();
                crate::diag::copy_counts::add(C::UntimedCommands, notes.saturating_sub(STAMPS as usize - 1) as u64);
            }
            #[cfg(feature = "diagnostics")]
            if timing() && started.elapsed() > std::time::Duration::from_millis(50) {
                let frequency = unsafe { self.queues[crate::submission::queue::host_queues::GRAPHICS].GetTimestampFrequency() }.unwrap_or(1);
                let commands = runs[i].notes.lock().unwrap_or_else(|e| e.into_inner()).len();
                tracing::debug!(target: "kelvaroq_gpu::host", ms = started.elapsed().as_millis(), commands, "host lists: a slow one (timing run)");
                for (ms, op) in runs[i].slowest(frequency, 6) {
                    tracing::debug!(target: "kelvaroq_gpu::host", "  slow list command, {ms:.1} ms: {op}");
                }
            }
            let _ = (i, started);
        }
        let _ = &firsts;
        crate::diag::card_time::skip_engine_lists();
        FINISHED.store(this_submission, Ordering::Release);
        let gpu = prepared.elapsed();
        SUBMISSION_US[0].fetch_add((prepared - started).as_micros() as u64, Ordering::Relaxed);
        SUBMISSION_US[1].fetch_add(gpu.as_micros() as u64, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::record_gpu_wait(gpu.as_micros() as u64, || {
            let pipelines: std::collections::BTreeSet<String> = runs
                .iter()
                .flat_map(|l| l.pipelines.lock().unwrap_or_else(|e| e.into_inner()).clone())
                .collect();
            let text = format!("{} lists, pipelines {pipelines:?}", runs.len());
            text.chars().take(1200).collect()
        });
        if gpu > std::time::Duration::from_millis(250) {
            let pipelines: std::collections::BTreeSet<String> = runs
                .iter()
                .flat_map(|l| l.pipelines.lock().unwrap_or_else(|e| e.into_inner()).clone())
                .collect();
            tracing::warn!(target: "kelvaroq_gpu::host", ms = gpu.as_millis(), lists = runs.len(), ?pipelines, "host submission: slow, over 250 ms");
        }
        if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
            super::fence_state::reporting(&self.device);
            for (n, run) in runs.iter().enumerate() {
                let pipelines = run.pipelines.lock().unwrap_or_else(|e| e.into_inner()).clone();
                tracing::error!(target: "kelvaroq_gpu::host", "the submission at the removal, list {n} of {}: pipelines {pipelines:?}", runs.len());
            }
            fail(format_args!(
                "host GPU device removed after a submission of {} lists{}{}",
                runs.len(),
                self.removal_data(runs, mesh_trail::Scope::Direct(this_submission)),
                last_notes(runs)
            ));
        }
        submitting(3, runs.len());
        crate::diag::vm_calls::set(crate::diag::vm_calls::SubmissionPhase::Back);
        let copying = std::time::Instant::now();
        if let Some(card) = &card {
            self.card_back(card, &mut submitted, &mut std::collections::HashSet::new());
        }
        let back = declarations::collect(runs, declarations);
        hand_back(&back);
        if let Some(card) = card {
            self.card_done(card);
        }
        #[cfg(feature = "diagnostics")]
        if !back.is_empty() {
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::BackSubmissions, 1);
        }
        #[cfg(feature = "diagnostics")]
        if back.is_empty() && runs.iter().all(|l| l.deferred().writes.is_empty()) {
            use crate::diag::copy_counts::{C, add};
            add(C::NothingBack, 1);
            add(C::NothingBackUs, gpu.as_micros() as u64);
        }
        COPY_BACK[0].fetch_add(copying.elapsed().as_micros() as u64, Ordering::Relaxed);
        for list in runs {
            read_backs(list);
            for &(at, what, bytes) in &list.deferred().writes {
                what.write(at as *mut u8, bytes);
            }
        }
        self.log_messages();
        submitting(0, 0);
        #[cfg(feature = "diagnostics")]
        crate::diag::copy_counts::mark_submission_exit(lock, before);
        if crate::host::late() {
            crate::memory::shadow::relay_fetched(*QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner()));
        }
        drop(submitted);
        bury(this_submission);
        working(was_working);
        None
    }
}

#[cfg(feature = "diagnostics")]
fn finish_slow_wait(event: HANDLE, what: &str) {
    loop {
        if unsafe { WaitForSingleObject(event, 1000) } != windows::Win32::Foundation::WAIT_TIMEOUT {
            return;
        }
        if let Some(host) = host()
            && unsafe { host.device.GetDeviceRemovedReason() }.is_err()
        {
            fail(format_args!("host GPU device removed while {what} waited for the card"));
        }
    }
}

pub(super) fn wait_card(event: HANDLE, what: &'static str) {
    let _noted = crate::diag::stall::doing(crate::diag::stall::Doing::CardWait, 0);
    #[cfg(feature = "diagnostics")]
    {
        let started = std::time::Instant::now();
        if unsafe { WaitForSingleObject(event, 10_000) } != windows::Win32::Foundation::WAIT_TIMEOUT {
            return;
        }
        tracing::warn!(target: "kelvaroq_gpu::host", what, "card wait: not ended after 10 s");
        unfinished_flights();
        finish_slow_wait(event, what);
        tracing::warn!(target: "kelvaroq_gpu::host", what, ms = started.elapsed().as_millis() as u64, "card wait: ended after all");
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        let _ = what;
        unsafe { WaitForSingleObject(event, INFINITE) };
    }
}

mod plan_reads;

pub(super) mod early;

pub(crate) fn send_early_said() -> String {
    early::said()
}

struct Empty {
    list: ID3D12CommandList,
    _allocator: ID3D12CommandAllocator,
}

unsafe impl Send for Empty {}
unsafe impl Sync for Empty {}

static EMPTY: std::sync::OnceLock<Option<Empty>> = std::sync::OnceLock::new();

fn make_empty(device: &ID3D12Device) -> Option<Empty> {
    unsafe {
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).ok()?;
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).ok()?;
        list.Close().ok()?;
        Some(Empty { list: list.cast().ok()?, _allocator: allocator })
    }
}

fn empty_list(device: &ID3D12Device) -> Option<ID3D12CommandList> {
    EMPTY.get_or_init(|| make_empty(device)).as_ref().map(|e| e.list.clone())
}

static GIVEN_UP_SENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn sent_for(device: &ID3D12Device, list: &HostList) -> ID3D12CommandList {
    let own = list.list.direct_list();
    if !list.given_up() {
        return own;
    }
    GIVEN_UP_SENT.fetch_add(1, Ordering::Relaxed);
    empty_list(device).unwrap_or_else(|| {
        fail(format_args!(
            "a command list given up for want of memory has no empty list to stand in its place"
        ))
    })
}
