// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use super::{Lower, Stop, Why};
use crate::ir::Value;
use crate::structure::{Bool, LaneExit};

const MOST_ARMS: usize = 4;

impl Lower<'_> {
    pub(super) fn live_edges(&self) -> HashSet<(Value, usize)> {
        let (p, st) = (self.x.p, self.x.st);
        let mut live = HashSet::new();
        let mut work: Vec<(Value, Vec<(Bool, bool)>)> =
            self.read_phis.iter().map(|&v| (v, Vec::new())).collect();
        let mut walked: HashMap<Value, Vec<Vec<(Bool, bool)>>> = HashMap::new();
        while let Some((v, arms)) = work.pop() {
            let Some(&(b, i)) = self.phi_at.get(&v) else {
                continue;
            };
            let before = walked.entry(v).or_default();
            if before
                .iter()
                .any(|earlier| earlier.iter().all(|arm| arms.contains(arm)))
            {
                continue;
            }
            before.push(arms.clone());
            let phi = &p.blocks[b].phis[i];
            for (n, &q) in p.blocks[b].preds.iter().enumerate() {
                if self.tail[q].is_none() {
                    continue;
                }
                let (join, from) = (p.blocks[b].offset, p.blocks[q].offset);
                if self
                    .rules
                    .unread
                    .iter()
                    .any(|u| u.join == join && u.from == from && u.regs.contains(&phi.reg))
                {
                    continue;
                }
                let next = match st.exits[q] {
                    LaneExit::Branch {
                        when,
                        taken,
                        not_taken,
                    } if taken != not_taken
                        && self.rpo[taken] > self.rpo[q]
                        && self.rpo[not_taken] > self.rpo[q]
                        && !st.wide.contains(&q)
                        && self
                            .ways
                            .get(q)
                            .copied()
                            .flatten()
                            .is_none_or(|way| way.to != b) =>
                    {
                        let mut more = arms.clone();
                        more.push((when, taken == b));
                        if more.len() > MOST_ARMS {
                            more.remove(0);
                        }
                        if !st.bools.meet(&more) {
                            continue;
                        }
                        more
                    }
                    _ if self.rpo[q] < self.rpo[b] => arms.clone(),
                    _ => Vec::new(),
                };
                live.insert((v, n));
                let arg = phi.args[n];
                if self.phi_at.contains_key(&arg) {
                    work.push((arg, next));
                }
            }
        }
        live
    }

    pub(super) fn fill_phis(&mut self) -> Result<(), Stop> {
        let mut zeroed: Vec<(Value, usize, Why)> = Vec::new();
        let mut first_reads = None;
        self.fill_round(&mut zeroed, &mut first_reads)?;
        while self.joins_waiting() {
            self.fill_round(&mut zeroed, &mut first_reads)?;
        }
        if let Some(retry) = self.zeroed_but_read(&zeroed, first_reads) {
            return Err(retry);
        }
        let counters = std::mem::take(&mut self.counters);
        for (count, incoming) in counters.into_values() {
            self.s.m.set_phi(count, incoming);
        }
        Ok(())
    }

    fn zeroed_but_read(
        &self,
        zeroed: &[(Value, usize, Why)],
        first_reads: Option<usize>,
    ) -> Option<Stop> {
        if first_reads.is_none_or(|read| read == self.read_phis.len()) {
            return None;
        }
        let live = self.live_edges();
        let &(phi, _, why) = zeroed
            .iter()
            .find(|edge| live.contains(&(edge.0, edge.1)))?;
        Some(Stop::Retry(phi, why))
    }
}
