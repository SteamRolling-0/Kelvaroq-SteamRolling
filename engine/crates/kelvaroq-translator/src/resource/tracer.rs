// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::structure::{Bool, LaneExit, Meets, Structured};

use super::Site;
use super::graph::{Graph, Term};

const LIVE_STEPS: usize = 8;

pub(super) type Fact = (Bool, bool);

pub(super) struct Tracer<'a> {
    pub(super) g: &'a Graph<'a>,
    pub(super) lanes: Option<&'a Structured>,
    meets: Meets,
    here: Option<Site>,
    pub(super) first_lane: bool,
    pub(super) copied: Vec<Site>,
}

impl<'a> Tracer<'a> {
    pub(super) fn new(g: &'a Graph<'a>, lanes: Option<&'a Structured>) -> Self {
        Tracer {
            g,
            lanes,
            meets: Meets::default(),
            here: None,
            first_lane: false,
            copied: Vec::new(),
        }
    }

    pub(super) fn enter(&mut self, site: Site) {
        self.here = Some(site);
    }

    pub(super) fn leave(&mut self) {
        self.here = None;
    }

    pub(super) fn meet(&mut self, facts: &[Fact]) -> bool {
        match self.lanes {
            Some(lanes) => lanes.bools.meet_seen(facts, &mut self.meets),
            None => true,
        }
    }

    pub(super) fn entry_facts(&self) -> Vec<Fact> {
        match (self.lanes, self.here) {
            (Some(lanes), Some((b, _))) => vec![(lanes.reach[b], true)],
            _ => Vec::new(),
        }
    }

    pub(super) fn push_edge(&self, facts: &mut Vec<Fact>, from: usize, to: usize) {
        let Some(lanes) = self.lanes else { return };
        facts.push((lanes.reach[from], true));
        if let LaneExit::Branch {
            when,
            taken,
            not_taken,
        } = lanes.exits[from]
            && taken != not_taken
        {
            facts.push((when, taken == to));
        }
    }

    pub(super) fn unique_edge(&mut self, block: usize, facts: &[Fact]) -> Option<usize> {
        let g = self.g;
        let preds = &g.p.blocks[block].preds;
        if self.lanes.is_none() || preds.len() < 2 || g.loop_header(block) {
            return None;
        }
        let mut possible = Vec::with_capacity(preds.len());
        for (j, &q) in preds.iter().enumerate() {
            let mut edge = facts.to_vec();
            self.push_edge(&mut edge, q, block);
            if self.meet(&edge) {
                possible.push(j);
            }
        }
        match possible[..] {
            [j] => Some(j),
            _ => None,
        }
    }

    pub(super) fn unique_edge_under_exec(&mut self, block: usize, facts: &[Fact]) -> Option<usize> {
        let guard = self.guard()?;
        let mut facts = facts.to_vec();
        facts.push((guard, true));
        self.unique_edge(block, &facts)
    }

    fn guard(&self) -> Option<Bool> {
        let (lanes, (b, i)) = (self.lanes?, self.here?);
        lanes.guards.get(b)?.get(i).copied().flatten()
    }

    pub(super) fn live(&mut self, term: Term) -> Term {
        let facts = self.entry_facts();
        if facts.is_empty() {
            return term;
        }
        let g = self.g;
        let mut term = term;
        for _ in 0..LIVE_STEPS {
            let Term::Val(v) = term else { break };
            let Some((block, phi)) = g.phi(v) else { break };
            let Some(j) = self.unique_edge(block, &facts) else {
                break;
            };
            term = g.origin(phi.args[j]);
        }
        term
    }

    pub(super) fn everywhere(&mut self, (b, i): Site, facts: &[Fact]) -> bool {
        let Some(lanes) = self.lanes else { return true };
        let Some(guard) = lanes
            .guards
            .get(b)
            .and_then(|row| row.get(i))
            .copied()
            .flatten()
        else {
            return true;
        };
        let mut skipped = facts.to_vec();
        skipped.push((lanes.reach[b], true));
        skipped.push((guard, false));
        !self.meet(&skipped)
    }
}
