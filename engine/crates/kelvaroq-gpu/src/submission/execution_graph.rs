// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Conservative resource-hazard planning for the GPU execution graph.
//!
//! This module deliberately does not submit work or reorder commands. It builds
//! explicit dependencies from declared resource ranges so later integration can
//! compare a graph schedule against the existing guest-ordered submission path.

use std::collections::HashMap;

/// Stable identity for a host resource during one graph-building epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ResourceId(u64);

impl ResourceId {
    pub(crate) const fn new(value: u64) -> Self {
        Self(value)
    }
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

    fn valid(self) -> bool {
        match self {
            Self::Buffer { start, end } => start < end,
            Self::Texture { first, end } => first < end,
        }
    }

    fn overlaps(self, other: Self) -> bool {
        match (self, other) {
            (Self::Buffer { start: a, end: b }, Self::Buffer { start: c, end: d }) => a < d && c < b,
            (Self::Texture { first: a, end: b }, Self::Texture { first: c, end: d }) => a < d && c < b,
            _ => false,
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

impl AccessMode {
    fn conflicts(self, other: Self) -> bool {
        self != Self::Read || other != Self::Read
    }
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

#[derive(Clone, Copy)]
struct PriorAccess {
    node: NodeId,
    range: ResourceRange,
    mode: AccessMode,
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
    accesses: HashMap<ResourceId, Vec<PriorAccess>>,
}

impl ExecutionGraph {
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
        if declared.iter().any(|access| !access.range.valid()) {
            return Err(GraphError::InvalidRange);
        }

        let node = NodeId(self.nodes.len());
        let mut depends_on = vec![false; self.nodes.len()];

        // Evaluate all accesses against the previous graph state before
        // publishing this node, so two accesses within one command never
        // create a self-dependency.
        for access in declared {
            if let Some(prior) = self.accesses.get(&access.resource) {
                for previous in prior {
                    if previous.range.overlaps(access.range) && previous.mode.conflicts(access.mode) {
                        depends_on[previous.node.0] = true;
                    }
                }
            }
        }

        let dependencies = depends_on
            .into_iter()
            .enumerate()
            .filter_map(|(index, required)| required.then_some(NodeId(index)))
            .collect();

        self.nodes.push(GraphNode { sequence, dependencies });
        for access in declared {
            self.accesses.entry(access.resource).or_default().push(PriorAccess {
                node,
                range: access.range,
                mode: access.mode,
            });
        }
        Ok(node)
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<&GraphNode> {
        self.nodes.get(id.0)
    }

    pub(crate) fn nodes(&self) -> &[GraphNode] {
        &self.nodes
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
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
