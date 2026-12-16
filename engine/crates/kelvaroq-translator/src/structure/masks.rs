// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Atom, Bool, EXEC, Inst, Join, Key, Lanes, PhiJoin, Reg, Value};

impl Lanes<'_> {
    pub(super) fn pair_read(&self, inst: &Inst, code: u8) -> Option<Key> {
        let lo = inst.read(Reg::S(code))?;
        let hi = if self.p.wave64 { inst.read(Reg::S(code.wrapping_add(1)))? } else { lo };
        Some((lo, hi))
    }

    pub(super) fn pair_written(&self, inst: &Inst, code: u8) -> Option<Key> {
        let lo = inst.write(Reg::S(code))?;
        let hi = if self.p.wave64 { inst.write(Reg::S(code.wrapping_add(1)))? } else { lo };
        Some((lo, hi))
    }

    pub(super) fn birth(&self, v: Value) -> usize {
        match self.defs.get(&v).or_else(|| self.phis.get(&v)) {
            Some(&(block, _)) => self.index[block],
            None => 0,
        }
    }

    pub(super) fn exec_of(&mut self, inst: &Inst) -> Bool {
        match self.pair_read(inst, EXEC) {
            Some(k) => self.mask(k).0,
            None => Bool::TRUE,
        }
    }

    pub(super) fn written_mask(&mut self, k: Key) -> (Bool, bool) {
        let p = self.p;
        let (lo, hi) = k;
        let (at_lo, at_hi) = (self.defs.get(&lo).copied(), self.defs.get(&hi).copied());
        let into_exec = |at: Option<(usize, usize)>, v: Value| {
            at.is_some_and(|(b, i)| {
                let writer = &p.blocks[b].insts[i];
                writer.write(Reg::S(EXEC)) == Some(v) || writer.write(Reg::S(EXEC + 1)) == Some(v)
            })
        };
        let derived = into_exec(at_lo, lo) || into_exec(at_hi, hi);
        let made = match (at_lo, at_hi) {
            (Some(a), Some(b)) if a == b => {
                let writer = &p.blocks[a.0].insts[a.1];
                self.scalar_op(writer).and_then(|op| op.dest).map(|(_, m)| m)
            }
            _ => None,
        };
        let m = match made {
            Some(m) => m,
            None => {
                let born = self.birth(lo).max(self.birth(hi));
                self.b.create_var(Atom::Opaque(lo, hi), born)
            }
        };
        (m, derived)
    }

    pub(super) fn join(&mut self, k: Key) -> Option<(Bool, bool)> {
        let (lo, hi) = k;
        let (phi_lo, phi_hi) = (self.phis.get(&lo).copied(), self.phis.get(&hi).copied());
        let block = match (phi_lo, phi_hi) {
            (None, None) => return None,
            (Some(a), Some(b)) if a.0 != b.0 => return None,
            (Some((b, _)), _) | (None, Some((b, _))) => b,
        };
        let p = self.p;
        let arg_of = |phi: Option<(usize, usize)>, word: Value, n: usize| {
            phi.map_or(word, |(b, i)| p.blocks[b].phis[i].args[n])
        };
        let args: Vec<Key> = (0..self.incoming[block].len())
            .map(|n| (arg_of(phi_lo, lo, n), arg_of(phi_hi, hi, n)))
            .collect();
        let id = if phi_lo.is_some() { lo } else { hi };
        let at = self.index[block];
        let mut derived = self.derived_phis.contains(&id);
        let mut forward = Vec::with_capacity(args.len());
        for (n, &arg) in args.iter().enumerate() {
            let (q, taken) = self.incoming[block][n];
            if self.index[q] < at {
                let (m, d) = self.mask(arg);
                derived |= d;
                let e = self.edge(self.first[q], q, taken);
                forward.push((e, m));
            } else {
                self.seen.push(arg);
            }
        }
        if forward.len() == args.len()
            && let Some(&(_, m)) = forward.first()
            && forward.iter().all(|&(_, other)| other == m)
        {
            return Some((m, derived));
        }
        if !self.unresolved.contains(&id) {
            for value in [true, false] {
                if self.brings_only(&forward, value) {
                    self.joins.push(Join { block, id, value, derived, args });
                    let constant = if value { Bool::TRUE } else { Bool::FALSE };
                    return Some((constant, derived));
                }
            }
        }
        if self.phi_join_ids.insert(id) {
            self.phi_joins.push(PhiJoin { block, id, derived, args });
        }
        Some((self.b.create_var(Atom::Phi(id), at), derived))
    }

    fn brings_only(&mut self, forward: &[(Bool, Bool)], value: bool) -> bool {
        forward.iter().all(|&(e, m)| {
            let wanted = if value { m } else { self.b.not(m) };
            self.b.implies(e, wanted)
        })
    }
}
