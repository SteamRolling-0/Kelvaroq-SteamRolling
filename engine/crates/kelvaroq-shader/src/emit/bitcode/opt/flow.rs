// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    BREAK_EDGE, BREAK_EFFECT, BREAK_SIDES, Bin, CHAIN, Cast, Effect, FLAT, Module, Op, RANGE_DEPTH, Term, Ty, TypeDef,
    V, broken, for_each_operand, map_operands, resolve, successors,
};

pub(super) const SIDES: usize = 6;
pub(super) const JOINS: usize = 6;
const ROUNDS: usize = 8;

fn arithmetic(name: &str, op: Option<i64>) -> bool {
    let Some(rest) = name.strip_prefix("dx.op.") else {
        return false;
    };
    let family = rest.split('.').next().unwrap_or_default();
    let known = matches!(
        family,
        "unary"
            | "binary"
            | "tertiary"
            | "quaternary"
            | "isSpecialFloat"
            | "unaryBits"
            | "binaryWithTwoOuts"
            | "binaryWithCarryOrBorrow"
            | "dot2"
            | "dot3"
            | "dot4"
            | "makeDouble"
            | "splitDouble"
            | "legacyF32ToF16"
            | "legacyF16ToF32"
    );
    known && matches!(op, Some(6..=42 | 44..=56 | 101 | 102 | 130 | 131))
}

impl Module {
    pub(super) fn flow(&mut self, passes: u32) -> bool {
        let (mut flat, mut chained) = (0, 0);
        for _ in 0..ROUNDS {
            let now = if passes & FLAT != 0 { self.flatten() } else { 0 };
            let joined = if passes & CHAIN != 0 { self.chain() } else { 0 };
            flat += now;
            chained += joined;
            if now + joined == 0 {
                break;
            }
        }
        if flat > 0 {
            crate::emit::fired("MV-FLAT");
        }
        if chained > 0 {
            crate::emit::fired("MV-CHAIN");
        }
        flat + chained > 0
    }

    fn reached_preds(&self, reached: &[bool]) -> Vec<Vec<usize>> {
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for (b, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &s in successors(blk.term).iter() {
                preds[s].push(b);
            }
        }
        preds
    }

    fn lane_dependent(&self, effects: &[Effect]) -> Vec<bool> {
        let lanes = |op: &Op| matches!(op, Op::Call(f, _) if effects[*f as usize] == Effect::Lanes);
        let mut from: Vec<bool> = self.insts.iter().map(|inst| lanes(&inst.op)).collect();
        loop {
            let mut changed = false;
            for i in 0..self.insts.len() {
                if from[i] {
                    continue;
                }
                let mut any = false;
                for_each_operand(&self.insts[i].op, |v| {
                    any |= matches!(v, V::Inst(j) if from[j as usize]);
                });
                if any {
                    from[i] = true;
                    changed = true;
                }
            }
            if !changed {
                return from;
            }
        }
    }

    fn number(&self, ty: Ty) -> bool {
        matches!(self.types[ty.0 as usize], TypeDef::Int(_) | TypeDef::Float | TypeDef::Double)
    }

    pub(super) fn speculable(&self, effects: &[Effect], i: u32) -> bool {
        let inst = &self.insts[i as usize];
        match &inst.op {
            Op::Phi(_) => false,
            _ if broken(BREAK_EFFECT) => true,
            Op::Bin(op, _, by) => match (op, self.int_bits(inst.ty)) {
                (Bin::UDiv | Bin::SDiv | Bin::URem, Some(_)) => false,
                (Bin::Shl | Bin::LShr | Bin::AShr, Some(bits)) => self.range(*by, RANGE_DEPTH).max < u64::from(bits),
                _ => self.number(inst.ty),
            },
            Op::Cast(op, _) => !matches!(op, Cast::FpToUi | Cast::FpToSi) && self.number(inst.ty),
            Op::Cmp(..) => true,
            Op::Select(..) => self.number(inst.ty),
            Op::Extract(..) => true,
            Op::Call(f, args) => {
                effects[*f as usize] == Effect::Pure
                    && arithmetic(&self.funcs[*f as usize].name, args.first().and_then(|&a| self.int_value(a)))
            }
            Op::Gep(..) | Op::Load(_) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => false,
        }
    }

    fn sides(&self, h: usize, t: usize, f: usize, preds: &[Vec<usize>]) -> Option<([Option<usize>; 2], usize)> {
        if t == f {
            return None;
        }
        let goes = |x: usize| -> Option<usize> {
            if x == h || x == 0 || preds[x].as_slice() != [h] || !self.blocks[x].phis.is_empty() {
                return None;
            }
            match self.blocks[x].term {
                Some(Term::Br(j)) if j != x && j != h => Some(j),
                _ => None,
            }
        };
        let (sides, join) = match (goes(t), goes(f)) {
            (Some(j), Some(k)) if j == k => ([Some(t), Some(f)], j),
            (Some(j), _) if j == f => ([Some(t), None], f),
            (_, Some(k)) if k == t => ([None, Some(f)], t),
            _ => return None,
        };
        (join != 0 && join != h).then_some((sides, join))
    }

    pub(super) fn flatten(&mut self) -> u32 {
        let effects = self.effects();
        let mut reached = self.reached();
        let live = self.alive(&effects, &reached);
        let is_live = |i: u32| live.get(i as usize).copied().unwrap_or(true);
        let from = self.lane_dependent(&effects);
        let lanes = |v: V| matches!(v, V::Inst(i) if from.get(i as usize).copied().unwrap_or(true));
        let mut preds = self.reached_preds(&reached);
        let mut made = 0;
        for h in 0..self.blocks.len() {
            if !reached[h] {
                continue;
            }
            let Some(Term::CondBr(c, t, f)) = self.blocks[h].term else {
                continue;
            };
            let Some((sides, join)) = self.sides(h, t, f, &preds) else {
                continue;
            };
            if lanes(c) {
                continue;
            }
            let mut weight = 0;
            let mut fits = true;
            for &x in sides.iter().flatten() {
                for &i in &self.blocks[x].body {
                    if !self.speculable(&effects, i) {
                        fits = false;
                    } else if is_live(i) {
                        weight += if matches!(self.insts[i as usize].op, Op::Call(..)) { 2 } else { 1 };
                    }
                }
            }
            if !fits || weight > SIDES {
                continue;
            }
            let from = [sides[0].unwrap_or(h), sides[1].unwrap_or(h)];
            let mut joins = Vec::new();
            let mut selects = 0;
            for &p in &self.blocks[join].phis {
                let Op::Phi(incoming) = &self.insts[p as usize].op else {
                    fits = false;
                    break;
                };
                let value = |b: usize| incoming.iter().find(|x| x.1 == b).map(|x| x.0);
                let (Some(yes), Some(no)) = (value(from[0]), value(from[1])) else {
                    fits = false;
                    break;
                };
                if yes != no {
                    if !self.number(self.insts[p as usize].ty) {
                        fits = false;
                        break;
                    }
                    selects += usize::from(is_live(p));
                }
                joins.push((p, yes, no));
            }
            if !fits || selects > JOINS {
                continue;
            }
            let mut moved = Vec::new();
            for &x in sides.iter().flatten() {
                moved.append(&mut self.blocks[x].body);
                self.blocks[x].term = Some(Term::Ret);
                reached[x] = false;
                preds[x].clear();
            }
            self.blocks[h].body.append(&mut moved);
            for (p, yes, no) in joins {
                let v = match (yes == no, broken(BREAK_SIDES)) {
                    (true, _) => yes,
                    (false, true) => self.select(h, c, no, yes),
                    (false, false) => self.select(h, c, yes, no),
                };
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|x| x.1 != from[0] && x.1 != from[1]);
                    incoming.push((v, h));
                }
            }
            self.blocks[h].term = Some(Term::Br(join));
            preds[join].retain(|&b| b != from[0] && b != from[1]);
            preds[join].push(h);
            made += 1;
        }
        made
    }

    pub(super) fn chain(&mut self) -> u32 {
        let reached = self.reached();
        let effects = self.effects();
        let mut from: Option<Vec<bool>> = None;
        let mut preds = self.reached_preds(&reached);
        let mut gone = vec![false; self.blocks.len()];
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut joined = 0;
        for p in 0..self.blocks.len() {
            if !reached[p] || gone[p] {
                continue;
            }
            loop {
                match self.blocks[p].term {
                    Some(Term::CondBr(c, t, f)) if t == f => {
                        let from = from.get_or_insert_with(|| self.lane_dependent(&effects));
                        if matches!(resolve(&repl, c), V::Inst(i) if from.get(i as usize).copied().unwrap_or(true)) {
                            break;
                        }
                        self.one_way(p, t, &mut preds);
                    }
                    Some(Term::Br(s)) if s != p && s != 0 && preds[s].as_slice() == [p] => {
                        if !self.blocks[s].body.iter().all(|&i| self.speculable(&effects, i)) {
                            break;
                        }
                        if !self.take_in(p, s, &mut preds, &mut repl) {
                            break;
                        }
                        gone[s] = true;
                    }
                    _ => break,
                }
                joined += 1;
            }
        }
        if joined == 0 {
            return 0;
        }
        for blk in &mut self.blocks {
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        joined
    }

    fn one_way(&mut self, p: usize, t: usize, preds: &mut [Vec<usize>]) {
        self.blocks[p].term = Some(Term::Br(t));
        for k in 0..self.blocks[t].phis.len() {
            let phi = self.blocks[t].phis[k];
            if let Op::Phi(incoming) = &mut self.insts[phi as usize].op
                && let Some(first) = incoming.iter().position(|x| x.1 == p)
            {
                let mut at = 0;
                incoming.retain(|x| {
                    at += 1;
                    x.1 != p || at - 1 == first
                });
            }
        }
        if let Some(at) = preds[t].iter().position(|&b| b == p) {
            preds[t].remove(at);
        }
    }

    fn take_in(&mut self, p: usize, s: usize, preds: &mut [Vec<usize>], repl: &mut [Option<V>]) -> bool {
        let mut values = Vec::with_capacity(self.blocks[s].phis.len());
        for &phi in &self.blocks[s].phis {
            let one = match &self.insts[phi as usize].op {
                Op::Phi(incoming) => incoming.iter().find(|x| x.1 == p).map(|x| x.0),
                _ => None,
            };
            match one {
                Some(v) if v != V::Inst(phi) => values.push((phi, v)),
                _ => return false,
            }
        }
        for (phi, v) in values {
            repl[phi as usize] = Some(v);
        }
        self.blocks[s].phis.clear();
        let mut body = std::mem::take(&mut self.blocks[s].body);
        self.blocks[p].body.append(&mut body);
        let term = self.blocks[s].term.replace(Term::Ret);
        self.blocks[p].term = term;
        let edge = if broken(BREAK_EDGE) { s } else { p };
        for &x in successors(term).iter() {
            for k in 0..self.blocks[x].phis.len() {
                let phi = self.blocks[x].phis[k];
                if let Op::Phi(incoming) = &mut self.insts[phi as usize].op {
                    for e in incoming.iter_mut().filter(|e| e.1 == s) {
                        e.1 = edge;
                    }
                }
            }
            for q in preds[x].iter_mut().filter(|q| **q == s) {
                *q = p;
            }
        }
        preds[s].clear();
        true
    }

    pub(crate) fn shape(&self) -> [u64; 3] {
        let reached = self.reached();
        let mut s = [0u64; 3];
        for (blk, _) in self.blocks.iter().zip(&reached).filter(|(_, r)| **r) {
            s[0] += 1;
            s[1] += u64::from(matches!(blk.term, Some(Term::CondBr(..))));
            s[2] += (blk.phis.len() + blk.body.len()) as u64;
        }
        s
    }
}
