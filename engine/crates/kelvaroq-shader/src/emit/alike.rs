// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use super::wave::{self, Shape};
use crate::gfx10::{Fields, Operand};
use crate::ir::{EXEC, Inst, Program, Reg, Value};
use crate::structure::{Atom, Bool, LaneExit, Structured};

struct Loop {
    header: usize,
    blocks: Vec<bool>,
    exits: Vec<usize>,
}

pub(super) struct Alike {
    same: HashSet<Value>,
    def: HashMap<Value, usize>,
    loops: Vec<Loop>,
    inside: Vec<Vec<usize>>,
    left_together: Vec<bool>,
    pub together: Vec<bool>,
    regions: Vec<(usize, Vec<bool>)>,
    pub all: Vec<bool>,
}

impl Alike {
    pub(super) fn holds(&self, v: Value, at: usize) -> bool {
        self.same.contains(&v) && self.one_round(v, at)
    }

    fn one_round(&self, v: Value, at: usize) -> bool {
        match self.def.get(&v) {
            None => true,
            Some(&d) => self.inside[d].iter().all(|&l| self.loops[l].blocks[at] || self.left_together[l]),
        }
    }

    pub(super) fn branches_around(&self, st: &Structured, needs: &[usize]) -> Option<Vec<usize>> {
        let mut out = Vec::new();
        for (d, region) in &self.regions {
            if !self.together[*d] && needs.iter().any(|&b| region.get(b).copied().unwrap_or(false)) {
                // The halves cannot vote on a scalar branch. A scalar is
                // non-uniform here only when it is computed where the wave is
                // split (such as a wave OR driving the loop this branch
                // closes). Once the lane-mask branches run wave-wide, the
                // retry examines that scalar again.
                if st.wave_any.get(*d).copied().flatten().is_some() {
                    out.push(*d);
                }
            }
        }
        Some(out)
    }
}

pub(super) fn find(p: &Program, st: &Structured, own_reads: &[Value]) -> Option<Alike> {
    let n = p.blocks.len();
    let regions = super::lower::branch_regions(st, true)?;
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; n];
    for (k, &b) in order.iter().enumerate() {
        index[b] = k;
    }
    let idom = crate::ir::idoms(&p.blocks, &order, &index);
    let dominates = |a: usize, mut b: usize| loop {
        if a == b {
            break true;
        }
        let d = idom.get(b).copied().unwrap_or(usize::MAX);
        if d == b || d == usize::MAX {
            break false;
        }
        b = d;
    };
    let succ = |b: usize| -> Vec<usize> {
        match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch { taken, not_taken, .. } => vec![taken, not_taken],
            LaneExit::End | LaneExit::Indirect => Vec::new(),
        }
    };
    let reached = |b: usize| index[b] != usize::MAX;
    let mut loops: Vec<Loop> = Vec::new();
    for &h in &order {
        let mut work: Vec<usize> = p.blocks[h].preds.iter().copied().filter(|&q| reached(q) && dominates(h, q)).collect();
        if work.is_empty() {
            continue;
        }
        let mut blocks = vec![false; n];
        blocks[h] = true;
        while let Some(b) = work.pop() {
            if !blocks[b] {
                blocks[b] = true;
                work.extend(p.blocks[b].preds.iter().copied().filter(|&q| reached(q)));
            }
        }
        let exits = (0..n)
            .filter(|&b| blocks[b] && matches!(st.exits[b], LaneExit::Branch { .. }) && succ(b).iter().any(|&t| !blocks[t]))
            .collect();
        loops.push(Loop { header: h, blocks, exits });
    }
    let inside: Vec<Vec<usize>> = (0..n).map(|b| (0..loops.len()).filter(|&l| loops[l].blocks[b]).collect()).collect();
    let between = |b: usize| -> Vec<usize> {
        let d = idom[b];
        if d == usize::MAX || d == b {
            return Vec::new();
        }
        let mut fwd = vec![false; n];
        let mut work = vec![d];
        while let Some(x) = work.pop() {
            if fwd[x] || x == b {
                continue;
            }
            fwd[x] = true;
            work.extend(succ(x));
        }
        let mut back = vec![false; n];
        let mut work: Vec<usize> = p.blocks[b].preds.clone();
        while let Some(x) = work.pop() {
            if back[x] || !reached(x) {
                continue;
            }
            back[x] = true;
            if x != d {
                work.extend(p.blocks[x].preds.iter().copied());
            }
        }
        (0..n).filter(|&x| fwd[x] && back[x]).collect()
    };
    let joins: HashMap<usize, Vec<usize>> =
        (0..n).filter(|&b| reached(b) && !p.blocks[b].phis.is_empty()).map(|b| (b, between(b))).collect();
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let mut def: HashMap<Value, usize> = HashMap::new();
    let mut same: HashSet<Value> = HashSet::new();
    for &(reg, v) in &p.inputs {
        if matches!(reg, Reg::S(c) if c != EXEC && c != EXEC + 1) {
            same.insert(v);
        }
    }
    let sections: Vec<HashMap<usize, wave::Section>> = (0..n).map(|b| wave::sections(p, b)).collect();
    for (b, block) in p.blocks.iter().enumerate() {
        for phi in &block.phis {
            def.insert(phi.value, b);
            if reached(b) && !matches!(phi.reg, Reg::S(c) if c == EXEC || c == EXEC + 1) && !is_mask(phi.value) {
                same.insert(phi.value);
            }
        }
        for inst in &block.insts {
            for &(reg, w) in &inst.writes {
                def.insert(w, b);
                let compare = matches!(inst.fields, Fields::Valu(_)) && matches!(reg, Reg::S(_)) && is_mask(w);
                if reached(b) && (compare || !is_mask(w)) && !matches!(reg, Reg::S(c) if c == EXEC || c == EXEC + 1) {
                    same.insert(w);
                }
            }
        }
    }
    let mut a = Alike {
        same,
        def,
        left_together: vec![true; loops.len()],
        loops,
        inside,
        together: vec![true; n],
        regions,
        all: vec![true; n],
    };
    loop {
        let bool_alike = |a: &Alike, b: Bool, at: usize| {
            st.bools.support(b).iter().all(|atom| match *atom {
                Atom::Uniform(v) | Atom::Lane(v) => a.holds(v, at),
                _ => false,
            })
        };
        let together: Vec<bool> = (0..n)
            .map(|b| match st.exits[b] {
                LaneExit::Branch { when, .. } => st.wide.contains(&b) || bool_alike(&a, when, b),
                _ => true,
            })
            .collect();
        a.together = together;
        a.left_together = a.loops.iter().map(|l| l.exits.iter().all(|&e| a.together[e])).collect();
        let mut all = vec![true; n];
        for (d, region) in &a.regions {
            if !a.together[*d] {
                for b in (0..n).filter(|&b| region[b]) {
                    all[b] = false;
                }
            }
        }
        a.all = all;
        let mut struck: Vec<Value> = Vec::new();
        for &b in &order {
            let block = &p.blocks[b];
            if !block.phis.is_empty() {
                let lp = a.loops.iter().position(|l| l.header == b);
                let latches = block.preds.iter().filter(|&&q| reached(q) && dominates(b, q)).count();
                let arrive = match lp {
                    Some(l) => {
                        let lo = &a.loops[l];
                        let entries = block.preds.iter().filter(|&&q| reached(q)).count() - latches;
                        let inner = latches <= 1
                            || (0..n).all(|x| !lo.blocks[x] || a.together[x]);
                        let outer = entries <= 1 || joins[&b].iter().all(|&x| lo.blocks[x] || a.together[x]);
                        inner && outer
                    }
                    None => joins[&b].iter().all(|&x| a.together[x]),
                };
                for phi in &block.phis {
                    if !a.same.contains(&phi.value) {
                        continue;
                    }
                    let ok = arrive
                        && block.preds.iter().zip(&phi.args).all(|(&q, &arg)| !reached(q) || a.holds(arg, q));
                    if !ok {
                        struck.push(phi.value);
                    }
                }
            }
            for (i, inst) in block.insts.iter().enumerate() {
                if !inst.writes.iter().any(|w| a.same.contains(&w.1)) {
                    continue;
                }
                if let Some((_, sec)) = sections[b].iter().find(|(s, sec)| i > **s && i < sec.end) {
                    for &(_, w) in &inst.writes {
                        let ok = match sec.shapes.get(&w) {
                            Some(&Shape::K(_)) => true,
                            Some(&Shape::Value(v)) => a.holds(v, b),
                            Some(&Shape::Active(..) | &Shape::ActiveF64(..)) => a.all[b],
                            _ => false,
                        };
                        if !ok && a.same.contains(&w) {
                            struck.push(w);
                        }
                    }
                    continue;
                }
                let (numbers, bits) = rule(p, st, &a, b, i, inst, own_reads, &bool_alike);
                for &(reg, w) in &inst.writes {
                    let compare = matches!(inst.fields, Fields::Valu(_)) && matches!(reg, Reg::S(_)) && is_mask(w);
                    let ok = if compare { bits } else { numbers };
                    if !ok && a.same.contains(&w) {
                        struck.push(w);
                    }
                }
            }
        }
        if struck.is_empty() {
            return Some(a);
        }
        for v in struck {
            a.same.remove(&v);
        }
    }
}

fn valu_alike(inst: &Inst, v: &crate::gfx10::Valu, mask_alike: &dyn Fn(Value) -> bool, holds: &dyn Fn(Value) -> bool) -> bool {
    let name = inst.name();
    if name.starts_with("v_interp") || name.starts_with("v_movrel") || name == "v_swaprel_b32" {
        return false;
    }
    if v.src.iter().any(|o| matches!(o, Operand::Const(251 | 252 | 254))) {
        return false;
    }
    let accumulates = name.starts_with("v_mac_")
        || name.starts_with("v_fmac_")
        || name.starts_with("v_pk_fmac_")
        || name.starts_with("v_dot2c_")
        || name.starts_with("v_dot4c_");
    if accumulates
        && let Some(Operand::Vector { reg, dwords }) = v.dst
        && !(reg..reg.saturating_add(dwords)).all(|r| inst.read(Reg::V(r)).is_some_and(holds))
    {
        return false;
    }
    let lanes = |code: u8| inst.read(Reg::S(code)).is_some_and(mask_alike);
    let selector = if name == "v_cndmask_b32" || name.ends_with("_co_ci_u32") {
        v.src.get(2).copied()
    } else if name.starts_with("v_div_fmas") {
        Some(Operand::Scalar { code: crate::ir::VCC, dwords: 1 })
    } else {
        None
    };
    match selector {
        None | Some(Operand::Const(128 | 193)) => {}
        Some(Operand::Scalar { code, .. }) if lanes(code) => {}
        Some(_) => return false,
    }
    true
}

pub(super) fn implicit_level(name: &str) -> bool {
    (name.starts_with("image_sample") || name.starts_with("image_gather4"))
        && !name.split('_').skip(2).any(|part| matches!(part, "l" | "lz" | "d" | "cd"))
}

#[allow(clippy::too_many_arguments)]
fn rule(
    p: &Program,
    st: &Structured,
    a: &Alike,
    b: usize,
    i: usize,
    inst: &Inst,
    own_reads: &[Value],
    bool_alike: &dyn Fn(&Alike, Bool, usize) -> bool,
) -> (bool, bool) {
    let name = inst.name();
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let exec = |r: Reg| matches!(r, Reg::S(c) if c == EXEC || c == EXEC + 1);
    let mask_alike = |v: Value| {
        let lo = st.highs.get(&v).copied().unwrap_or(v);
        st.masks.get(&lo).is_some_and(|&m| bool_alike(a, m, b))
    };
    let operands = || {
        let regs = crate::ir::operand_reads(p, inst);
        inst.reads.iter().filter(|r| regs.contains(&r.0) && !exec(r.0)).all(|&(reg, x)| match reg {
            Reg::S(_) if is_mask(x) => mask_alike(x),
            _ => a.holds(x, b),
        })
    };
    let guard = || match st.guards[b][i] {
        None => true,
        Some(g) => {
            bool_alike(a, g, b)
                && inst.writes.iter().filter(|w| matches!(w.0, Reg::V(_))).all(|w| inst.read(w.0).is_none_or(|old| a.holds(old, b)))
        }
    };
    match &inst.fields {
        Fields::Sop { .. } => {
            let masky = inst.writes.iter().any(|&(r, w)| matches!(r, Reg::S(_)) && (is_mask(w) || exec(r)));
            if masky {
                (a.all[b], false)
            } else if super::lower::reads_mask_as_data(st, inst) {
                let ok = inst.reads.iter().all(|&(reg, x)| {
                    if exec(reg) || is_mask(x) {
                        let lo = st.highs.get(&x).copied().unwrap_or(x);
                        a.def.get(&lo).is_none_or(|&d| a.all[d])
                    } else {
                        a.holds(x, b)
                    }
                });
                (ok, false)
            } else {
                (inst.reads.iter().all(|&(_, x)| a.holds(x, b)), false)
            }
        }
        Fields::Smem { .. } => (inst.reads.iter().all(|&(_, x)| a.holds(x, b)), false),
        Fields::Valu(v) => {
            match name {
                "v_readfirstlane_b32" => {
                    if inst.writes.iter().any(|w| own_reads.contains(&w.1)) {
                        return (false, false);
                    }
                    let src = match v.src.first() {
                        Some(&Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)),
                        _ => None,
                    };
                    return (src.is_some_and(|x| a.holds(x, b)) || a.all[b], false);
                }
                "v_readlane_b32" => return (a.all[b], false),
                _ => {}
            }
            if v.dpp.is_some()
                || v.sdwa.is_some()
                || name.starts_with("v_mbcnt")
                || name.starts_with("v_cmpx")
                || name.contains("lane")
            {
                return (false, false);
            }
            if super::exact::on(super::exact::Piece::Alike) && !valu_alike(inst, v, &mask_alike, &|x| a.holds(x, b)) {
                super::fired("EXACT-ALIKE");
                return (false, false);
            }
            if v.src.iter().any(|o| matches!(*o, Operand::Scalar { code, .. } if code == EXEC || code == EXEC + 1)) {
                return (false, false);
            }
            let ops = operands();
            (ops && guard(), ops)
        }
        Fields::Buffer { .. } if name.starts_with("buffer_load_") => (operands() && guard(), false),
        Fields::Image { .. }
            if name.starts_with("image_load") || name.starts_with("image_sample") || name.starts_with("image_gather") =>
        {
            if super::exact::on(super::exact::Piece::Alike) && implicit_level(name) {
                super::fired("EXACT-ALIKE");
                return (false, false);
            }
            (operands() && guard(), false)
        }
        _ => (false, false),
    }
}
