// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::card_copies::{CardPlan, RELAY_FETCH};
use super::deferred::Step;
use super::fence_state::{self, Reach};
use super::flights::{Late, line};
use super::lists::touched;
use super::structure_access::StructureBytes;
use crate::submission::execution_graph::{AccessMode, ExecutionGraph, ResourceAccess, ResourceId, ResourceRange};

#[derive(Default)]
pub(super) struct PreludeNotes {
    pub(super) moves: Vec<usize>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct TextureAccess {
    write: bool,
    bracket: bool,
}

#[derive(Default)]
pub(super) struct Touch {
    pub(super) textures: FastMap<usize, TextureAccess>,
    pub(super) reads: FastSet<usize>,
    pub(super) writes: FastSet<usize>,
    pub(super) steps: FastSet<usize>,
    pub(super) held: FastSet<usize>,
    pub(super) card: FastSet<usize>,
    pub(super) copied_into: Vec<usize>,
    range_graph: Option<ExecutionGraph>,
    structures: StructureBytes,
    from: u64,
}

impl Touch {
    pub(super) fn of(runs: &[&HostList], card: Option<&CardPlan>, noted: &PreludeNotes, from: u64) -> Touch {
        use std::sync::Arc;
        let mut t = Touch { from, ..Touch::default() };
        let mut accesses = Vec::new();
        let mut valid_ranges = true;

        for list in runs {
            if list.may_hold(touched::NAMED) {
                for (&key, n) in touched::lock(&list.named).iter() {
                    t.textures.entry(key).or_default().write |= n.write;
                }
            }
            {
                let deferred = list.deferred();
                for step in &deferred.copies {
                    match step {
                        Step::Refresh(shadow, address, len, _) | Step::Exact(shadow, address, len, _) => {
                            let resource = Arc::as_ptr(shadow) as usize;
                            t.reads.insert(resource);
                            valid_ranges &= append_range(
                                &mut accesses,
                                resource,
                                *address,
                                *len,
                                AccessMode::Read,
                            );
                        }
                        Step::GpuWrite(shadow, address, len) => {
                            let resource = Arc::as_ptr(shadow) as usize;
                            t.writes.insert(resource);
                            valid_ranges &= append_range(
                                &mut accesses,
                                resource,
                                *address,
                                *len,
                                AccessMode::Write,
                            );
                        }
                        _ => {}
                    }
                }
                for &key in deferred.copies_held.keys() {
                    t.held.insert(key);
                }
            }
            for (shadow, address, len) in list.card_declared.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                let resource = Arc::as_ptr(shadow) as usize;
                t.writes.insert(resource);
                valid_ranges &= append_range(
                    &mut accesses,
                    resource,
                    *address,
                    *len,
                    AccessMode::Write,
                );
            }
            for (shadow, address, len, source) in list.card_closed.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                let destination = Arc::as_ptr(shadow) as usize;
                let source = Arc::as_ptr(source) as usize;
                t.writes.insert(destination);
                t.steps.insert(source);
                valid_ranges &= append_range(
                    &mut accesses,
                    destination,
                    *address,
                    *len,
                    AccessMode::Write,
                );
                valid_ranges &= append_range(
                    &mut accesses,
                    source,
                    *address,
                    *len,
                    AccessMode::Read,
                );
            }
            if list.may_hold(touched::CARD_READS) {
                for &(shadow, start, end) in touched::lock(&list.card_reads).iter() {
                    t.steps.insert(shadow);
                    valid_ranges &= match end.checked_sub(start) {
                        Some(len) => append_range(
                            &mut accesses,
                            shadow,
                            start,
                            len,
                            AccessMode::Read,
                        ),
                        None => false,
                    };
                }
            }
            if list.may_hold(touched::COPIED_INTO) {
                let into = touched::lock(&list.copied_into);
                t.copied_into.extend(into.iter().copied());
            }
        }

        t.copied_into.sort_unstable();
        t.copied_into.dedup();
        t.structures = StructureBytes::of(runs.iter().map(|list| list.structures()));
        for &key in &noted.moves {
            t.textures.entry(key).or_insert(TextureAccess { write: false, bracket: false }).bracket = true;
        }
        if let Some(plan) = card {
            t.card.extend(plan.ranges.iter().map(|r| Arc::as_ptr(&r.shadow) as usize));
        }
        t.range_graph = valid_ranges.then(|| graph_for_accesses(&accesses)).flatten();
        t
    }

    pub(super) fn names(&self, shadow: usize) -> bool {
        self.held.contains(&shadow)
            || self.reads.contains(&shadow)
            || self.writes.contains(&shadow)
            || self.steps.contains(&shadow)
            || self.card.contains(&shadow)
    }
}


/// Append a checked guest-memory range to the submission's access stream.
/// Zero-length accesses retain their resource identity in Touch's coarse sets,
/// but do not create a dependency interval.
fn append_range(
    accesses: &mut Vec<ResourceAccess>,
    resource: usize,
    offset: usize,
    size: usize,
    mode: AccessMode,
) -> bool {
    if size == 0 {
        return true;
    }
    let (Ok(resource), Ok(offset), Ok(size)) = (
        u64::try_from(resource),
        u64::try_from(offset),
        u64::try_from(size),
    ) else {
        return false;
    };
    let Some(range) = ResourceRange::buffer(offset, size) else {
        return false;
    };
    accesses.push(ResourceAccess::new(ResourceId::new(resource), range, mode));
    true
}

fn graph_for_accesses(accesses: &[ResourceAccess]) -> Option<ExecutionGraph> {
    ExecutionGraph::snapshot(accesses).ok()
}

/// Test helper mirroring the previous map-based snapshot construction.
#[cfg(test)]
fn graph_for_ranges(

    reads: &FastMap<usize, Vec<(usize, usize)>>,
    writes: &FastMap<usize, Vec<(usize, usize)>>,
    steps: &FastMap<usize, Vec<(usize, usize)>>,
) -> Option<ExecutionGraph> {
    let mut accesses = Vec::new();
    for (ranges, mode) in [
        (reads, AccessMode::Read),
        (steps, AccessMode::Read),
        (writes, AccessMode::Write),
    ] {
        for (&resource, spans) in ranges {
            for &(from, to) in spans {
                let size = to.checked_sub(from)?;
                if size == 0 {
                    continue;
                }
                let range = ResourceRange::buffer(
                    u64::try_from(from).ok()?,
                    u64::try_from(size).ok()?,
                )?;
                accesses.push(ResourceAccess::new(
                    ResourceId::new(u64::try_from(resource).ok()?),
                    range,
                    mode,
                ));
            }
        }
    }
    let mut graph = ExecutionGraph::default();
    graph.push(0, &accesses).ok()?;
    Some(graph)
}

#[derive(Default)]
struct Conflict {
    order: bool,
    textures: bool,
    ranges: bool,
    held: bool,
    structures: bool,
}

fn meet(a: &Touch, b: &Touch) -> Conflict {
    meet_with_async(a, b, super::compute_queue::asynchronous())
}

fn meet_with_async(a: &Touch, b: &Touch, async_compute: bool) -> Conflict {
    let mut s = Conflict::default();
    for (k, u) in &a.textures {
        let Some(v) = b.textures.get(k) else { continue };
        if u.write || v.write {
            s.order = true;
            s.textures = true;
        } else if u.bracket || v.bracket {
            s.order = true;
        }
    }
    s.ranges = match (&a.range_graph, &b.range_graph) {
        (Some(left), Some(right)) => left.snapshots_conflict(right),
        _ => true,
    };
    s.order |= s.ranges;
    s.order |= a.writes.iter().any(|key| b.card.contains(key))
        || b.writes.iter().any(|key| a.card.contains(key));
    if !a.card.is_empty() && !b.card.is_empty() {
        s.order = true;
    }
    s.held = a.held.iter().any(|k| b.names(*k)) || b.held.iter().any(|k| a.names(*k));
    if async_compute {
        s.order |= s.held || buffer_conflict(a, b);
    }
    s.structures = a.structures.meet(&b.structures);
    s
}

// Async queues retain the pre-ATLAS whole-resource write ordering until
// resource-state and host access extents can be proven safe at subresource
// granularity. Guest byte-range disjointness alone is not sufficient proof.
fn buffer_conflict(a: &Touch, b: &Touch) -> bool {
    a.writes.iter().any(|key| b.names(*key))
        || b.writes.iter().any(|key| a.names(*key))
        || a.copied_into.iter().any(|key| b.copied_into.binary_search(key).is_ok())
}

fn untold(t: &Touch, newest: &Touch) -> u32 {
    t.textures.iter().filter(|(k, u)| u.bracket && !u.write && !newest.textures.contains_key(*k)).count() as u32
}

fn bracketed(t: &Touch, f: &Touch, floor: u64) -> u32 {
    let into = floor > f.from;
    f.textures.iter().filter(|(k, u)| u.bracket && (into || !u.write) && !t.textures.contains_key(*k)).count() as u32
}

fn across(
    queue: usize,
    t: &Touch,
    flights: &[(u64, Option<&Touch>)],
    waited: u64,
    floor: u64,
) -> Across {
    let mut shared = 0;
    let mut structures = 0;
    let mut pairs = [0u64; 3];
    let (mut latest, mut found) = (0, [0u32; 2]);
    for &(fence, other) in flights {
        let Some(other) = other else {
            shared = fence;
            continue;
        };
        let s = meet(t, other);
        if s.order {
            shared = fence;
        }
        if s.structures {
            structures = fence;
        }
        for (n, on) in pairs.iter_mut().zip([s.textures, s.ranges, s.held]) {
            *n += u64::from(on);
        }
        if fence > waited {
            let n = bracketed(t, other, floor);
            if n > 0 {
                latest = fence;
                found[1] += n;
            }
        }
    }
    crate::submission::queue::host_queues::unordered(queue, pairs);
    if let Some(&(fence, Some(newest))) = flights.last()
        && fence > waited
    {
        let n = untold(t, newest);
        if n > 0 {
            latest = fence;
            found[0] = n;
        }
    }
    Across {
        shared,
        structures,
        untold: (latest > 0).then_some((latest, found)),
    }
}

struct Across {
    shared: u64,
    structures: u64,
    untold: Option<(u64, [u32; 2])>,
}

impl Across {
    fn conflict(&self) -> (u64, usize) {
        use crate::submission::queue::host_queues::{WHY_SHARED, WHY_STRUCTURES};
        if self.structures > self.shared {
            (self.structures, WHY_STRUCTURES)
        } else {
            (self.shared, WHY_SHARED)
        }
    }
}

impl Host {
    pub(super) fn order(&self, queue: usize, value: u64, why: usize) -> bool {
        let mut waited = self.waited.lock().unwrap_or_else(|e| e.into_inner());
        if value <= waited[queue] {
            return false;
        }
        match self.reach(&self.fences[crate::submission::queue::host_queues::other(queue)], value) {
            Reach::Reached => return false,
            Reach::Running => {}
            Reach::Lost => {
                drop(waited);
                fence_state::stop("the order between the host queues");
            }
        }
        super::issue::wait(
            self,
            &self.queues[queue],
            &self.fences[crate::submission::queue::host_queues::other(queue)],
            value,
            "a host queue could not be told to wait for the other",
        );
        waited[queue] = value;
        crate::submission::queue::host_queues::waited(queue, why);
        crate::diag::card_time::behind(queue, crate::diag::card_time::WAIT_ON_OTHER_QUEUE);
        super::issue::put(self, super::issue::Call::ClockWait { queue, value });
        true
    }

    pub(super) fn clock_wait(&self, queue: usize, value: u64) {
        if let Some(clock) = self.ensure_gpu_clock() {
            let mut state = clock.state.lock().unwrap_or_else(|e| e.into_inner());
            let before = state.sent[queue];
            state.waits[queue].push_back((before, value));
            drop(state);
            clock.waits[queue].notify_one();
        }
    }

    pub(super) fn flights<R>(&self, of: usize, floor: u64, f: impl FnOnce(&[(u64, Option<&Touch>)], u64) -> R) -> Option<R> {
        let latest = self.signalled[of].load(Ordering::Acquire);
        let waited = self.waited.lock().unwrap_or_else(|e| e.into_inner())[crate::submission::queue::host_queues::other(of)];
        let Some(done) = self.completed(&self.fences[of]) else {
            fence_state::stop("the flights of a host queue");
        };
        let floor = floor.max(done);
        if latest <= floor {
            return None;
        }
        let line = line();
        let flights: Vec<(u64, Option<&Touch>)> = line
            .line
            .iter()
            .filter_map(|item| match item {
                Late::Run(flight) if flight.queue == of && flight.fence > floor => Some((flight.fence, flight.touch.as_deref())),
                _ => None,
            })
            .collect();
        if flights.is_empty() {
            return None;
        }
        Some(f(&flights, waited))
    }

    pub(super) fn graphics_send(&self, kind: usize, touches: impl Fn(&Touch) -> bool) {
        self.sends_made.store(true, Ordering::Relaxed);
        let decided = self.flights(crate::submission::queue::host_queues::COMPUTE, 0, |flights, waited| {
            let mut latest = None;
            let mut named = false;
            for &(fence, touch) in flights {
                if fence > waited {
                    latest = Some(fence);
                    if !named && touch.is_none_or(&touches) {
                        named = true;
                    }
                }
            }
            Some((latest?, named))
        });
        if let Some(Some((latest, named))) = decided {
            let why = if named { crate::submission::queue::host_queues::WHY_SEND } else { crate::submission::queue::host_queues::WHY_UNTOLD };
            if self.order(crate::submission::queue::host_queues::GRAPHICS, latest, why) && !named {
                crate::submission::queue::host_queues::untold_send(kind);
            }
        }
    }

    pub(super) fn sends_signal(&self, submitted: &mut [u64; 2], late: bool) {
        if !self.sends_made.swap(false, Ordering::Relaxed) || !late {
            return;
        }
        match self.signal(submitted, crate::submission::queue::host_queues::GRAPHICS) {
            Ok(value) => self.sends_at.store(value, Ordering::Release),
            Err(e) => fail(format_args!("the sends to the graphics queue could not be followed by a signal ({e})")),
        }
    }

    pub(super) fn title_ordered(&self, queue: usize, after: [u64; 2]) -> u64 {
        let other = after[crate::submission::queue::host_queues::other(queue)];
        self.ordered[queue].fetch_max(other, Ordering::AcqRel).max(other)
    }

    pub(super) fn order_graphics_submission(&self, g: &Touch, floor: u64) {
        use crate::submission::queue::host_queues::{COMPUTE, GRAPHICS};
        let Some(seen) = self.flights(COMPUTE, floor, |flights, waited| {
            across(GRAPHICS, g, flights, waited, floor)
        }) else {
            return;
        };
        let (value, why) = seen.conflict();
        self.order(GRAPHICS, value, why);
        if let Some((latest, found)) = seen.untold {
            let waited = self.order(GRAPHICS, latest, crate::submission::queue::host_queues::WHY_UNTOLD);
            crate::submission::queue::host_queues::untold_textures(GRAPHICS, found, waited);
        }
    }

    pub(super) fn order_compute_submission(&self, c: &Touch, title: u64, floor: u64, setup: bool) {
        use crate::submission::queue::host_queues::{
            COMPUTE, GRAPHICS, WHY_SHARED, WHY_STRUCTURES,
        };
        let mut need = (title, crate::submission::queue::host_queues::WHY_TITLE);
        let mut raise = |value: u64, why: usize| {
            if value > need.0 {
                need = (value, why);
            }
        };
        if setup {
            raise(self.signalled[GRAPHICS].load(Ordering::Acquire), crate::submission::queue::host_queues::WHY_SETUP);
        }
        raise(self.sends_at.load(Ordering::Acquire), crate::submission::queue::host_queues::WHY_SEND);
        let mut found = [0; 2];
        if let Some(seen) = self.flights(GRAPHICS, floor, |flights, waited| {
            across(COMPUTE, c, flights, waited, floor)
        }) {
            raise(seen.shared, WHY_SHARED);
            raise(seen.structures, WHY_STRUCTURES);
            if let Some((latest, textures)) = seen.untold {
                raise(latest, crate::submission::queue::host_queues::WHY_UNTOLD);
                found = textures;
            }
        }
        let (value, why) = need;
        let waited = self.order(COMPUTE, value, why) && why == crate::submission::queue::host_queues::WHY_UNTOLD;
        if found != [0; 2] {
            crate::submission::queue::host_queues::untold_textures(COMPUTE, found, waited);
        }
    }

    pub(super) fn behind_fetch(&self) {
        let mark = {
            let mut mark = RELAY_FETCH.lock().unwrap_or_else(|e| e.into_inner());
            match mark.as_mut() {
                Some(m) if m.told < m.value => {
                    m.told = m.value;
                    Some((m.fence.clone(), m.value))
                }
                _ => None,
            }
        };
        let Some((fence, value)) = mark else { return };
        match self.reach(&fence, value) {
            Reach::Reached => return,
            Reach::Running => {}
            Reach::Lost => fence_state::stop("the compute queue's order after the relay's fetch"),
        }
        super::issue::wait(
            self,
            &self.queues[crate::submission::queue::host_queues::COMPUTE],
            &fence,
            value,
            "the compute queue could not be told to wait for the relay's fetch",
        );
        crate::submission::queue::host_queues::waited(crate::submission::queue::host_queues::COMPUTE, crate::submission::queue::host_queues::WHY_FETCH);
        crate::diag::card_time::behind(crate::submission::queue::host_queues::COMPUTE, crate::diag::card_time::WAIT_ON_RELAY_FETCH);
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(resource: usize, entries: &[(usize, usize)]) -> FastMap<usize, Vec<(usize, usize)>> {
        let mut map = FastMap::default();
        map.insert(resource, entries.to_vec());
        map
    }

    #[test]
    fn direct_access_capture_matches_joined_range_snapshots() {
        let reads = ranges(1, &[(0, 64), (32, 96)]);
        let writes = ranges(2, &[(128, 192), (160, 224)]);
        let steps = ranges(3, &[(256, 320), (300, 352)]);
        let mut direct = Vec::new();

        for (entries, mode) in [
            (&reads, AccessMode::Read),
            (&steps, AccessMode::Read),
            (&writes, AccessMode::Write),
        ] {
            for (&resource, spans) in entries {
                for &(from, to) in spans {
                    assert!(append_range(
                        &mut direct,
                        resource,
                        from,
                        to - from,
                        mode,
                    ));
                }
            }
        }

        let compacted = graph_for_accesses(&direct).unwrap();
        let previous = graph_for_ranges(&reads, &writes, &steps).unwrap();
        assert_eq!(compacted.snapshots_conflict(&previous), previous.snapshots_conflict(&compacted));
        assert!(compacted.snapshots_conflict(&previous));
    }

    #[test]
    fn checked_range_capture_omits_empty_ranges_and_rejects_overflow() {
        let mut accesses = Vec::new();
        assert!(append_range(&mut accesses, 1, 64, 0, AccessMode::Read));
        assert!(accesses.is_empty());
        assert!(!append_range(&mut accesses, 1, usize::MAX, 1, AccessMode::Write));
        assert!(accesses.is_empty());
        assert!(append_range(&mut accesses, 1, 0, 16, AccessMode::Write));
        assert_eq!(accesses.len(), 1);
    }

    #[test]
    fn queue_order_graph_snapshots_match_buffer_hazard_semantics() {
        let empty = FastMap::default();
        let read_a = graph_for_ranges(&ranges(1, &[(0, 64)]), &empty, &empty).unwrap();
        let read_b = graph_for_ranges(&ranges(1, &[(32, 96)]), &empty, &empty).unwrap();
        assert!(!read_a.snapshots_conflict(&read_b));

        let write = graph_for_ranges(&empty, &ranges(1, &[(32, 64)]), &empty).unwrap();
        assert!(write.snapshots_conflict(&read_a));

        let disjoint_write = graph_for_ranges(&empty, &ranges(1, &[(96, 128)]), &empty).unwrap();
        assert!(!write.snapshots_conflict(&disjoint_write));

        let different_shadow = graph_for_ranges(&empty, &ranges(2, &[(32, 64)]), &empty).unwrap();
        assert!(!write.snapshots_conflict(&different_shadow));
    }

    #[test]
    fn card_step_ranges_remain_exact_graph_read_hazards() {
        let empty = FastMap::default();
        let write = graph_for_ranges(&empty, &ranges(1, &[(0, 64)]), &empty).unwrap();

        let step_overlap = graph_for_ranges(&empty, &empty, &ranges(1, &[(32, 48)])).unwrap();
        assert!(write.snapshots_conflict(&step_overlap));

        let step_disjoint = graph_for_ranges(&empty, &empty, &ranges(1, &[(64, 96)])).unwrap();
        assert!(!write.snapshots_conflict(&step_disjoint));

        let step_read = graph_for_ranges(&ranges(1, &[(0, 64)]), &empty, &empty).unwrap();
        assert!(!step_read.snapshots_conflict(&step_overlap));
    }

    #[test]
    fn empty_queue_order_ranges_are_ignored() {
        let empty = FastMap::default();
        let write = graph_for_ranges(&empty, &ranges(1, &[(0, 64)]), &empty).unwrap();
        let no_op = graph_for_ranges(&empty, &ranges(1, &[(64, 64)]), &empty).unwrap();
        assert!(!write.snapshots_conflict(&no_op));
    }

    fn touch_snapshot(
        reads: &FastMap<usize, Vec<(usize, usize)>>,
        writes: &FastMap<usize, Vec<(usize, usize)>>,
    ) -> Touch {
        let empty = FastMap::default();
        let mut touch = Touch::default();
        touch.range_graph = graph_for_ranges(reads, writes, &empty);
        touch.reads.extend(reads.keys().copied());
        touch.writes.extend(writes.keys().copied());
        touch
    }

    #[test]
    fn async_queue_order_conservatively_serializes_resource_writes() {
        let empty = FastMap::default();
        let writer = touch_snapshot(&empty, &ranges(1, &[(0, 64)]));
        let disjoint_reader = touch_snapshot(&ranges(1, &[(64, 128)]), &empty);
        let overlapping_reader = touch_snapshot(&ranges(1, &[(32, 96)]), &empty);
        let disjoint_writer = touch_snapshot(&empty, &ranges(1, &[(64, 128)]));

        // Preserve the pre-ATLAS whole-resource write hazard across async
        // queues until GPU-based validation proves finer-grained overlap safe.
        assert!(meet_with_async(&writer, &disjoint_reader, true).order);
        assert!(meet_with_async(&writer, &overlapping_reader, true).order);
        assert!(meet_with_async(&writer, &disjoint_writer, true).order);
    }

    #[test]
    fn unknown_range_metadata_forces_conservative_queue_ordering() {
        let mut unknown = Touch::default();
        unknown.writes.insert(1);
        let known_disjoint = touch_snapshot(
            &FastMap::default(),
            &ranges(1, &[(128, 192)]),
        );

        // A missing snapshot cannot prove the byte ranges disjoint. Even the
        // non-async path must fall back to the old conservative ordering.
        assert!(meet_with_async(&unknown, &known_disjoint, false).order);
        assert!(meet_with_async(&unknown, &known_disjoint, true).order);
    }

    #[test]
    fn concurrent_read_only_accesses_remain_independent() {
        let first = touch_snapshot(&ranges(1, &[(0, 64)]), &FastMap::default());
        let second = touch_snapshot(&ranges(1, &[(32, 96)]), &FastMap::default());

        assert!(!meet_with_async(&first, &second, false).order);
        assert!(!meet_with_async(&first, &second, true).order);
    }

    #[test]
    fn shared_copy_destinations_remain_a_conservative_cross_queue_hazard() {
        let a = Touch { copied_into: vec![0x1000], ..Touch::default() };
        let same_destination = Touch { copied_into: vec![0x1000], ..Touch::default() };
        let different_destination = Touch { copied_into: vec![0x2000], ..Touch::default() };

        assert!(buffer_conflict(&a, &same_destination));
        assert!(!buffer_conflict(&a, &different_destination));
    }

    #[test]
    fn invalid_queue_order_ranges_disable_the_snapshot() {
        let empty = FastMap::default();
        let invalid = ranges(1, &[(64, 32)]);
        assert!(graph_for_ranges(&empty, &invalid, &empty).is_none());
        assert!(graph_for_ranges(&empty, &empty, &invalid).is_none());
    }
}
