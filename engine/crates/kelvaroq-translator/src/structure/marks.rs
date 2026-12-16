// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use super::{Atom, Bool, EXEC, Key, Lanes, PhiJoin, Reg};
use crate::ir::Left;

#[derive(Default)]
pub(super) struct Marked {
    pub(super) left: HashMap<usize, Bool>,
    pub(super) revived: HashSet<(usize, usize)>,
    pub(super) leaks: HashSet<usize>,
}

impl Lanes<'_> {
    pub(super) fn settle_marks(
        &mut self,
        marks: &[Left],
        joins: &[PhiJoin],
        brought: &[Vec<Bool>],
        execs: &[Vec<Option<Bool>>],
        cond: &[Bool],
    ) -> Marked {
        let mut out = Marked::default();
        for mark in marks {
            let Some(jump) = self.left[mark.block] else {
                continue;
            };
            let stay = self.b.not(jump);
            let known = self.trusted_joins(mark, joins, brought, stay);
            self.revive(mark, execs, cond, known, stay, &mut out.revived);
            if self.hands_on_strays(mark, cond, known, stay) {
                out.leaks.insert(mark.block);
            }
            out.left.insert(mark.block, self.b.given(jump, cond[mark.block]));
        }
        out
    }

    fn trusted_joins(
        &mut self,
        mark: &Left,
        joins: &[PhiJoin],
        brought: &[Vec<Bool>],
        stay: Bool,
    ) -> Bool {
        let mut trusted: Vec<usize> =
            (0..joins.len()).filter(|&j| mark.region[joins[j].block]).collect();
        loop {
            let mut known = Bool::TRUE;
            for &j in &trusted {
                let born = self.index[joins[j].block];
                let phi = self.b.create_var(Atom::Phi(joins[j].id), born);
                let not_phi = self.b.not(phi);
                let says = self.b.or(not_phi, stay);
                known = self.b.and(known, says);
            }
            let before = trusted.len();
            trusted.retain(|&j| {
                brought[j].iter().all(|&lanes| {
                    let assumed = self.b.and(lanes, known);
                    self.b.implies(assumed, stay)
                })
            });
            if trusted.len() == before {
                return known;
            }
        }
    }

    fn revive(
        &mut self,
        mark: &Left,
        execs: &[Vec<Option<Bool>>],
        cond: &[Bool],
        known: Bool,
        stay: Bool,
        revived: &mut HashSet<(usize, usize)>,
    ) {
        for (x, row) in execs.iter().enumerate() {
            if !mark.region[x] {
                continue;
            }
            for (i, exec) in row.iter().enumerate() {
                let Some(e) = *exec else {
                    continue;
                };
                let reaching = self.b.and(e, cond[x]);
                let assumed = self.b.and(reaching, known);
                if !self.b.implies(assumed, stay) {
                    revived.insert((x, i));
                }
            }
        }
    }

    fn hands_on_strays(&mut self, mark: &Left, cond: &[Bool], known: Bool, stay: Bool) -> bool {
        let p = self.p;
        let mut handed: Vec<(Key, Bool)> = Vec::new();
        for (t, block) in p.blocks.iter().enumerate() {
            if mark.region[t] {
                continue;
            }
            let exec_lo = block.phis.iter().find(|phi| phi.reg == Reg::S(EXEC));
            let exec_hi = block.phis.iter().find(|phi| phi.reg == Reg::S(EXEC + 1));
            for n in 0..self.incoming[t].len() {
                let (q, taken) = self.incoming[t][n];
                let (true, Some(phi)) = (mark.region[q], exec_lo) else {
                    continue;
                };
                let lo = phi.args[n];
                let hi = match exec_hi {
                    Some(high) if p.wave64 => high.args[n],
                    _ => lo,
                };
                let e = self.edge(cond[q], q, taken);
                handed.push(((lo, hi), e));
            }
            for inst in &block.insts {
                if let Some(k) = self.pair_read(inst, EXEC)
                    && let Some(&(home, _)) = self.defs.get(&k.0).or_else(|| self.phis.get(&k.0))
                    && mark.region[home]
                {
                    handed.push((k, Bool::TRUE));
                }
            }
        }
        let mut strays = false;
        for (k, e) in handed {
            let Some(&m) = self.masks.get(&k).or_else(|| self.other.get(&k)) else {
                continue;
            };
            let reaching = self.b.and(m, e);
            let assumed = self.b.and(reaching, known);
            if !self.b.implies(assumed, stay) {
                strays = true;
            }
        }
        strays
    }
}
