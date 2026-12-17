// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Conservative resource-hazard planning for the GPU execution graph.
//!
//! The graph stores only the live hazard frontier for each resource interval:
//! the most recent writer and readers since that writer. Older accesses are
//! retired from the interval state as soon as a later write supersedes them.

use std::collections::HashMap;

/// Stable identity for a host resource during one graph-building epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ResourceId(u64);

impl ResourceId {
    pub(crate) const fn new(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RangeKind {
    Buffer,
    Texture,
}

/// A half-open range in a buffer or texture's linear subresource namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResourceRange {
    Buffer { start: u64, end: u64 },
    Texture { first: u32, end: u32 },
}

impl ResourceRange {
    /// Construct a non-empty buffer byte range. Returns `None` on overflow or
    /// when `size` is zero.
    pub(crate) fn buffer(offset: u64, size: u64) -> Option<Self> {
        let end = offset.checked_add(size)?;
        (size != 0).then_some(Self::Buffer { start: offset, end })
    }

    /// Construct a non-empty half-open texture subresource range.
    pub(crate) fn texture(first: u32, count: u32) -> Option<Self> {
        let end = first.checked_add(count)?;
        (count != 0).then_some(Self::Texture { first, end })
    }

    fn key(self) -> Option<(RangeKind, u64, u64)> {
        match self {
            Self::Buffer { start, end } if start < end => Some((RangeKind::Buffer, start, end)),
            Self::Texture { first, end } if first < end => {
                Some((RangeKind::Texture, u64::from(first), u64::from(end)))
            }
            _ => None,
        }
    }
}

/// Whether a command consumes, produces, or both consumes and produces data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccessMode {
    Read,
    Write,
    ReadWrite,
}

/// One declared resource access made by a graph node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResourceAccess {
    resource: ResourceId,
    range: ResourceRange,
    mode: AccessMode,
}

impl ResourceAccess {
    pub(crate) const fn new(resource: ResourceId, range: ResourceRange, mode: AccessMode) -> Self {
        Self { resource, range, mode }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NodeId(usize);

impl NodeId {
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GraphNode {
    sequence: u64,
    dependencies: Vec<NodeId>,
}

impl GraphNode {
    pub(crate) const fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(crate) fn dependencies(&self) -> &[NodeId] {
        &self.dependencies
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GraphError {
    InvalidRange,
    SequenceNotIncreasing { previous: u64, next: u64 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Readers {
    #[default]
    None,
    One(NodeId),
    Many(Vec<NodeId>),
}

impl Readers {
    fn insert(&mut self, node: NodeId) {
        match self {
            Self::None => *self = Self::One(node),
            Self::One(existing) if *existing == node => {}
            Self::One(existing) => {
                let first = *existing;
                *self = Self::Many(vec![first, node]);
            }
            Self::Many(nodes) if !nodes.contains(&node) => nodes.push(node),
            Self::Many(_) => {}
        }
    }

    fn for_each(&self, mut f: impl FnMut(NodeId)) {
        match self {
            Self::None => {}
            Self::One(node) => f(*node),
            Self::Many(nodes) => {
                for &node in nodes {
                    f(node);
                }
            }
        }
    }

    fn clear(&mut self) {
        *self = Self::None;
    }

    fn is_empty(&self) -> bool {
        matches!(self, Self::None)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Segment {
    kind: RangeKind,
    start: u64,
    end: u64,
    writer: Option<NodeId>,
    readers: Readers,
}

impl Segment {
    fn empty(kind: RangeKind, start: u64, end: u64) -> Self {
        Self { kind, start, end, writer: None, readers: Readers::None }
    }

    fn split(&mut self, at: u64) -> Option<Self> {
        if at <= self.start || at >= self.end {
            return None;
        }
        let mut right = self.clone();
        right.start = at;
        self.end = at;
        Some(right)
    }

    fn same_frontier(&self, other: &Self) -> bool {
        self.kind == other.kind && self.writer == other.writer && self.readers == other.readers
    }
}

#[derive(Default)]
struct ResourceHazards {
    segments: Vec<Segment>,
}

impl ResourceHazards {
    fn split_at(&mut self, kind: RangeKind, at: u64) {
        if let Some(index) = self
            .segments
            .iter()
            .position(|segment| segment.kind == kind && segment.start < at && at < segment.end)
            && let Some(right) = self.segments[index].split(at)
        {
            self.segments.insert(index + 1, right);
        }
    }

    fn cover(&mut self, kind: RangeKind, start: u64, end: u64) {
        self.split_at(kind, start);
        self.split_at(kind, end);

        // Splits preserve the existing order. Insert uncovered gaps directly
        // into that order instead of sorting the whole interval set per access.
        let mut cursor = start;
        let mut index = 0;
        while index < self.segments.len() {
            let segment = &self.segments[index];
            if segment.kind < kind || (segment.kind == kind && segment.end <= start) {
                index += 1;
                continue;
            }
            if segment.kind > kind || segment.start >= end {
                break;
            }
            if cursor < segment.start {
                let gap_end = segment.start.min(end);
                self.segments.insert(index, Segment::empty(kind, cursor, gap_end));
                index += 1;
                cursor = gap_end;
                continue;
            }
            cursor = cursor.max(segment.end);
            index += 1;
        }
        if cursor < end {
            self.segments.insert(index, Segment::empty(kind, cursor, end));
        }
    }

    fn apply(
        &mut self,
        kind: RangeKind,
        start: u64,
        end: u64,
        mode: AccessMode,
        node: NodeId,
        dependencies: &mut Vec<NodeId>,
    ) {
        self.cover(kind, start, end);
        let writes = matches!(mode, AccessMode::Write | AccessMode::ReadWrite);

        for segment in self.segments.iter_mut().filter(|segment| {
            segment.kind == kind && start <= segment.start && segment.end <= end
        }) {
            if let Some(writer) = segment.writer
                && writer != node
            {
                dependencies.push(writer);
            }

            if writes {
                segment.readers.for_each(|reader| {
                    if reader != node {
                        dependencies.push(reader);
                    }
                });
                segment.writer = Some(node);
                segment.readers.clear();
            } else {
                segment.readers.insert(node);
            }
        }
        self.merge();
    }

    fn merge(&mut self) {
        let mut merged: Vec<Segment> = Vec::with_capacity(self.segments.len());
        for segment in self.segments.drain(..) {
            if let Some(previous) = merged.last_mut()
                && previous.end == segment.start
                && previous.same_frontier(&segment)
            {
                previous.end = segment.end;
            } else {
                merged.push(segment);
            }
        }
        self.segments = merged;
    }
}

#[derive(Clone, Copy)]
struct AccessEvent {
    kind: RangeKind,
    at: u64,
    reads: i64,
    writes: i64,
}

/// Builds a deterministic, conservative dependency graph.
///
/// Dependencies are generated for overlapping RAW, WAR and WAW accesses.
/// Read-after-read pairs remain independent. Buffer byte ranges and texture
/// subresource ranges are tracked separately. The builder preserves insertion
/// order and rejects non-monotonic guest sequence numbers; it does not itself
/// claim that any reordering is safe.
#[derive(Default)]
pub(crate) struct ExecutionGraph {
    nodes: Vec<GraphNode>,
    resources: HashMap<ResourceId, ResourceHazards>,
}

impl ExecutionGraph {
    /// Build a compact, single-submission access snapshot in one sorted sweep.
    /// Unlike repeated `push` calls, this avoids splitting and re-merging the
    /// resource interval tree once per declared access.
    pub(crate) fn snapshot(declared: &[ResourceAccess]) -> Result<Self, GraphError> {
        let mut events: HashMap<ResourceId, Vec<AccessEvent>> = HashMap::new();
        for access in declared {
            let (kind, start, end) = access.range.key().ok_or(GraphError::InvalidRange)?;
            let (reads, writes) = match access.mode {
                AccessMode::Read => (1, 0),
                AccessMode::Write => (0, 1),
                AccessMode::ReadWrite => (0, 1),
            };
            let entries = events.entry(access.resource).or_default();
            entries.push(AccessEvent { kind, at: start, reads, writes });
            entries.push(AccessEvent { kind, at: end, reads: -reads, writes: -writes });
        }

        let node = NodeId(0);
        let mut resources = HashMap::with_capacity(events.len());
        for (resource, mut events) in events {
            events.sort_unstable_by_key(|event| (event.kind, event.at));
            let mut segments: Vec<Segment> = Vec::new();
            let (mut active_reads, mut active_writes) = (0i64, 0i64);
            let mut previous: Option<(RangeKind, u64)> = None;
            let mut index = 0;

            while index < events.len() {
                let (kind, at) = (events[index].kind, events[index].at);

                // Emit the interval between event positions using the active
                // access counts from the previous boundary.
                if let Some((previous_kind, previous_at)) = previous
                    && previous_kind == kind
                    && previous_at < at
                    && (active_reads > 0 || active_writes > 0)
                {
                    let next = Segment {
                        kind,
                        start: previous_at,
                        end: at,
                        writer: (active_writes > 0).then_some(node),
                        readers: if active_reads > 0 { Readers::One(node) } else { Readers::None },
                    };
                    if let Some(last) = segments.last_mut()
                        && last.end == next.start
                        && last.same_frontier(&next)
                    {
                        last.end = next.end;
                    } else {
                        segments.push(next);
                    }
                }

                // Apply every start/end event at this exact boundary together.
                let mut read_delta = 0i64;
                let mut write_delta = 0i64;
                while index < events.len()
                    && events[index].kind == kind
                    && events[index].at == at
                {
                    read_delta += events[index].reads;
                    write_delta += events[index].writes;
                    index += 1;
                }
                active_reads += read_delta;
                active_writes += write_delta;
                debug_assert!(active_reads >= 0 && active_writes >= 0);
                if active_reads < 0 || active_writes < 0 {
                    return Err(GraphError::InvalidRange);
                }

                previous = Some((kind, at));
            }
            debug_assert_eq!(active_reads, 0);
            debug_assert_eq!(active_writes, 0);
            resources.insert(resource, ResourceHazards { segments });
        }

        // Adjacent intervals with the same access mode are joined. The event
        // sweep above can emit boundaries when one access ends as another starts.
        for state in resources.values_mut() {
            state.merge();
        }

        Ok(Self {
            nodes: vec![GraphNode { sequence: 0, dependencies: Vec::new() }],
            resources,
        })
    }

    pub(crate) fn push(
        &mut self,
        sequence: u64,
        declared: &[ResourceAccess],
    ) -> Result<NodeId, GraphError> {
        if let Some(previous) = self.nodes.last().map(GraphNode::sequence)
            && sequence <= previous
        {
            return Err(GraphError::SequenceNotIncreasing { previous, next: sequence });
        }
        if declared.iter().any(|access| access.range.key().is_none()) {
            return Err(GraphError::InvalidRange);
        }

        let node = NodeId(self.nodes.len());
        // Keep dependency storage proportional to actual hazards, not the
        // total number of previously recorded nodes.
        let mut dependencies = Vec::new();

        for access in declared {
            let (kind, start, end) = access.range.key().expect("ranges validated before graph mutation");
            self.resources.entry(access.resource).or_default().apply(
                kind,
                start,
                end,
                access.mode,
                node,
                &mut dependencies,
            );
        }

        dependencies.sort_unstable_by_key(|dependency| dependency.index());
        dependencies.dedup();

        self.nodes.push(GraphNode { sequence, dependencies });
        Ok(node)
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<&GraphNode> {
        self.nodes.get(id.0)
    }

    pub(crate) fn nodes(&self) -> &[GraphNode] {
        &self.nodes
    }

    /// Reports whether two single-submission snapshots contain an overlapping
    /// read/write, write/read, or write/write interval for the same resource.
    /// Read/read overlap is intentionally independent.
    pub(crate) fn snapshots_conflict(&self, other: &Self) -> bool {
        for (resource, left) in &self.resources {
            let Some(right) = other.resources.get(resource) else { continue };
            let (mut a, mut b) = (0, 0);
            while a < left.segments.len() && b < right.segments.len() {
                let x = &left.segments[a];
                let y = &right.segments[b];
                if x.kind < y.kind {
                    a += 1;
                    continue;
                }
                if y.kind < x.kind {
                    b += 1;
                    continue;
                }
                if x.start < y.end && y.start < x.end {
                    let x_writes = x.writer.is_some();
                    let y_writes = y.writer.is_some();
                    let x_accesses = x_writes || !x.readers.is_empty();
                    let y_accesses = y_writes || !y.readers.is_empty();
                    if (x_writes && y_accesses) || (y_writes && x_accesses) {
                        return true;
                    }
                }
                if x.end <= y.end {
                    a += 1;
                } else {
                    b += 1;
                }
            }
        }
        false
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    #[cfg(test)]
    fn segment_count(&self, resource: ResourceId) -> usize {
        self.resources.get(&resource).map_or(0, |state| state.segments.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(resource: u64, offset: u64, size: u64, mode: AccessMode) -> ResourceAccess {
        ResourceAccess::new(ResourceId::new(resource), ResourceRange::buffer(offset, size).unwrap(), mode)
    }

    fn texture(resource: u64, first: u32, count: u32, mode: AccessMode) -> ResourceAccess {
        ResourceAccess::new(ResourceId::new(resource), ResourceRange::texture(first, count).unwrap(), mode)
    }

    fn deps(graph: &ExecutionGraph, id: NodeId) -> Vec<usize> {
        graph.node(id).unwrap().dependencies().iter().map(|dependency| dependency.index()).collect()
    }

    #[test]
    fn overlapping_write_read_and_write_write_accesses_depend_on_prior_nodes() {
        let mut graph = ExecutionGraph::default();
        let write = graph.push(10, &[buffer(1, 0, 128, AccessMode::Write)]).unwrap();
        let read = graph.push(20, &[buffer(1, 64, 64, AccessMode::Read)]).unwrap();
        let write_again = graph.push(30, &[buffer(1, 96, 64, AccessMode::Write)]).unwrap();

        assert_eq!(deps(&graph, write), vec![]);
        assert_eq!(deps(&graph, read), vec![0]);
        assert_eq!(deps(&graph, write_again), vec![0, 1]);
    }

    #[test]
    fn read_read_and_disjoint_ranges_do_not_create_dependencies() {
        let mut graph = ExecutionGraph::default();
        let first = graph.push(1, &[buffer(7, 0, 64, AccessMode::Read)]).unwrap();
        let second = graph.push(2, &[buffer(7, 0, 64, AccessMode::Read)]).unwrap();
        let disjoint = graph.push(3, &[buffer(7, 64, 64, AccessMode::Write)]).unwrap();

        assert!(deps(&graph, first).is_empty());
        assert!(deps(&graph, second).is_empty());
        assert!(deps(&graph, disjoint).is_empty());
    }

    #[test]
    fn texture_subresources_are_tracked_independently() {
        let mut graph = ExecutionGraph::default();
        let mip_zero = graph.push(1, &[texture(9, 0, 1, AccessMode::Write)]).unwrap();
        let mip_one = graph.push(2, &[texture(9, 1, 1, AccessMode::Read)]).unwrap();
        let both = graph.push(3, &[texture(9, 0, 2, AccessMode::Read)]).unwrap();

        assert!(deps(&graph, mip_zero).is_empty());
        assert!(deps(&graph, mip_one).is_empty());
        assert_eq!(deps(&graph, both), vec![0]);
    }

    #[test]
    fn buffer_and_texture_ranges_never_alias_by_accident() {
        let mut graph = ExecutionGraph::default();
        graph.push(1, &[buffer(3, 0, 4096, AccessMode::Write)]).unwrap();
        let texture_access = ResourceAccess::new(
            ResourceId::new(3),
            ResourceRange::texture(0, 1).unwrap(),
            AccessMode::Read,
        );
        let node = graph.push(2, &[texture_access]).unwrap();
        assert!(deps(&graph, node).is_empty());
    }

    #[test]
    fn invalid_ranges_and_non_monotonic_sequences_are_rejected_without_mutation() {
        assert!(ResourceRange::buffer(u64::MAX, 1).is_none());
        assert!(ResourceRange::buffer(0, 0).is_none());
        assert!(ResourceRange::texture(u32::MAX, 1).is_none());
        assert!(ResourceRange::texture(0, 0).is_none());

        let mut graph = ExecutionGraph::default();
        graph.push(5, &[buffer(1, 0, 8, AccessMode::Write)]).unwrap();
        assert_eq!(
            graph.push(5, &[]),
            Err(GraphError::SequenceNotIncreasing { previous: 5, next: 5 })
        );
        let invalid = ResourceAccess::new(
            ResourceId::new(2),
            ResourceRange::Buffer { start: 4, end: 4 },
            AccessMode::Read,
        );
        assert_eq!(graph.push(6, &[invalid]), Err(GraphError::InvalidRange));
        assert_eq!(graph.len(), 1);
    }

    #[test]
    fn one_node_with_multiple_accesses_never_depends_on_itself() {
        let mut graph = ExecutionGraph::default();
        let node = graph
            .push(
                1,
                &[
                    buffer(1, 0, 64, AccessMode::Write),
                    buffer(1, 32, 64, AccessMode::Read),
                ],
            )
            .unwrap();
        assert!(deps(&graph, node).is_empty());

        let later_write = graph.push(2, &[buffer(1, 32, 64, AccessMode::Write)]).unwrap();
        assert_eq!(deps(&graph, later_write), vec![0]);
    }

    #[test]
    fn partial_overlaps_split_and_preserve_independent_hazards() {
        let mut graph = ExecutionGraph::default();
        graph.push(1, &[buffer(1, 0, 100, AccessMode::Write)]).unwrap();
        let middle_read = graph.push(2, &[buffer(1, 20, 20, AccessMode::Read)]).unwrap();
        let middle_write = graph.push(3, &[buffer(1, 30, 20, AccessMode::Write)]).unwrap();
        let left_read = graph.push(4, &[buffer(1, 0, 10, AccessMode::Read)]).unwrap();
        let left_write = graph.push(5, &[buffer(1, 0, 10, AccessMode::Write)]).unwrap();

        assert_eq!(deps(&graph, middle_read), vec![0]);
        assert_eq!(deps(&graph, middle_write), vec![0, 1]);
        assert_eq!(deps(&graph, left_read), vec![0]);
        assert_eq!(deps(&graph, left_write), vec![0, 3]);
    }

    #[test]
    fn a_new_write_retires_the_old_reader_frontier() {
        let mut graph = ExecutionGraph::default();
        let writer = graph.push(1, &[buffer(1, 0, 64, AccessMode::Write)]).unwrap();
        let mut readers = Vec::new();
        for sequence in 2..=34 {
            readers.push(graph.push(sequence, &[buffer(1, 0, 64, AccessMode::Read)]).unwrap());
        }
        let replacement = graph.push(35, &[buffer(1, 0, 64, AccessMode::Write)]).unwrap();
        let next = graph.push(36, &[buffer(1, 0, 64, AccessMode::Write)]).unwrap();

        let mut expected: Vec<usize> = vec![writer.index()];
        expected.extend(readers.iter().map(|id| id.index()));
        assert_eq!(deps(&graph, replacement), expected);
        assert_eq!(deps(&graph, next), vec![replacement.index()]);
        assert_eq!(graph.segment_count(ResourceId::new(1)), 1);
    }

    #[test]
    fn adjacent_intervals_with_identical_frontiers_are_coalesced() {
        let mut graph = ExecutionGraph::default();
        graph.push(
            1,
            &[
                buffer(1, 0, 32, AccessMode::Write),
                buffer(1, 32, 32, AccessMode::Write),
            ],
        ).unwrap();
        assert_eq!(graph.segment_count(ResourceId::new(1)), 1);
    }

    #[test]
    fn mixed_resource_intervals_remain_sorted_and_non_overlapping() {
        let mut graph = ExecutionGraph::default();
        graph
            .push(
                1,
                &[
                    buffer(1, 64, 32, AccessMode::Write),
                    texture(1, 3, 2, AccessMode::Write),
                ],
            )
            .unwrap();
        graph
            .push(
                2,
                &[
                    buffer(1, 0, 128, AccessMode::Read),
                    texture(1, 0, 8, AccessMode::Read),
                ],
            )
            .unwrap();

        let state = graph.resources.get(&ResourceId::new(1)).unwrap();
        for pair in state.segments.windows(2) {
            let (left, right) = (&pair[0], &pair[1]);
            assert!(
                left.kind < right.kind || (left.kind == right.kind && left.end <= right.start),
                "segments are not sorted and disjoint: {left:?} then {right:?}"
            );
        }
    }

    #[test]
    fn submission_snapshots_conflict_only_on_overlapping_writes() {
        let mut writer = ExecutionGraph::default();
        writer.push(1, &[buffer(1, 16, 32, AccessMode::Write)]).unwrap();

        let mut read_overlap = ExecutionGraph::default();
        read_overlap.push(1, &[buffer(1, 32, 16, AccessMode::Read)]).unwrap();
        assert!(writer.snapshots_conflict(&read_overlap));

        let mut write_overlap = ExecutionGraph::default();
        write_overlap.push(1, &[buffer(1, 24, 8, AccessMode::Write)]).unwrap();
        assert!(writer.snapshots_conflict(&write_overlap));

        let mut read_only = ExecutionGraph::default();
        read_only.push(1, &[buffer(1, 16, 32, AccessMode::Read)]).unwrap();
        assert!(!read_only.snapshots_conflict(&read_overlap));

        let mut disjoint = ExecutionGraph::default();
        disjoint.push(1, &[buffer(1, 48, 16, AccessMode::Write)]).unwrap();
        assert!(!writer.snapshots_conflict(&disjoint));

        let mut other_resource = ExecutionGraph::default();
        other_resource.push(1, &[buffer(2, 16, 32, AccessMode::Write)]).unwrap();
        assert!(!writer.snapshots_conflict(&other_resource));
    }

    #[test]
    fn dependencies_from_multiple_segments_are_sorted_and_deduplicated() {
        let mut graph = ExecutionGraph::default();
        graph
            .push(
                1,
                &[
                    buffer(1, 0, 16, AccessMode::Write),
                    buffer(1, 32, 16, AccessMode::Write),
                ],
            )
            .unwrap();
        let joined = graph.push(2, &[buffer(1, 0, 48, AccessMode::Read)]).unwrap();
        assert_eq!(deps(&graph, joined), vec![0]);
    }

    #[test]
    fn sorted_snapshot_matches_incremental_graph_hazard_semantics() {
        let declared = [
            buffer(1, 0, 64, AccessMode::Read),
            buffer(1, 32, 64, AccessMode::Write),
            buffer(1, 128, 32, AccessMode::ReadWrite),
            texture(1, 0, 2, AccessMode::Read),
            texture(1, 1, 2, AccessMode::Write),
            buffer(2, 0, 128, AccessMode::Write),
        ];
        let snapshot = ExecutionGraph::snapshot(&declared).unwrap();
        let mut incremental = ExecutionGraph::default();
        incremental.push(0, &declared).unwrap();

        let probes = [
            [buffer(1, 0, 16, AccessMode::Read)],
            [buffer(1, 80, 16, AccessMode::Read)],
            [buffer(1, 96, 16, AccessMode::Write)],
            [texture(1, 0, 1, AccessMode::Read)],
            [texture(1, 2, 1, AccessMode::Read)],
            [buffer(2, 64, 16, AccessMode::Read)],
            [buffer(3, 0, 128, AccessMode::Write)],
        ];
        for probe in probes {
            let probe = ExecutionGraph::snapshot(&probe).unwrap();
            assert_eq!(
                snapshot.snapshots_conflict(&probe),
                incremental.snapshots_conflict(&probe),
            );
        }
        assert_eq!(snapshot.nodes().len(), 1);
    }

    #[test]
    fn sorted_snapshot_rejects_invalid_intervals() {
        let invalid = [ResourceAccess::new(
            ResourceId::new(1),
            ResourceRange::Buffer { start: 10, end: 10 },
            AccessMode::Write,
        )];
        assert!(matches!(
            ExecutionGraph::snapshot(&invalid),
            Err(GraphError::InvalidRange)
        ));
        assert!(ExecutionGraph::snapshot(&[]).unwrap().resources.is_empty());
    }

    #[test]
    fn dependencies_are_deterministic_and_deduplicated() {
        let mut graph = ExecutionGraph::default();
        graph
            .push(
                1,
                &[
                    buffer(1, 0, 64, AccessMode::Write),
                    buffer(2, 0, 64, AccessMode::Write),
                ],
            )
            .unwrap();
        let node = graph
            .push(
                2,
                &[
                    buffer(1, 0, 64, AccessMode::Read),
                    buffer(2, 0, 64, AccessMode::Read),
                ],
            )
            .unwrap();
        assert_eq!(deps(&graph, node), vec![0]);
        assert_eq!(graph.nodes().len(), 2);
    }
}
