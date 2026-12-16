// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::gfx10::{Fields, NULL, Operand, Valu};
use crate::ir::{Inst, NONE, Phi, Program, Reg, Value, reverse_postorder};
use crate::{HwStage, RootParam, ShaderError};

use super::{Site, inline};

const ROUNDS: usize = 64;
const COPY_LIMIT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Term {
    Imm(u32),
    Val(Value),
}

impl Term {
    pub(super) fn value(self) -> Option<Value> {
        match self {
            Term::Val(v) => Some(v),
            Term::Imm(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Def {
    Unknown,
    Input(Reg),
    Phi {
        block: usize,
        index: usize,
    },
    Write {
        site: Site,
        slot: usize,
    },
}

#[derive(Clone, Copy)]
pub(super) struct Writer<'a> {
    pub(super) site: Site,
    pub(super) inst: &'a Inst,
    pub(super) slot: usize,
}

impl Writer<'_> {
    pub(super) fn name(&self) -> &'static str {
        self.inst.name()
    }

    pub(super) fn reg(&self) -> Reg {
        self.inst.writes[self.slot].0
    }
}

pub(super) struct Graph<'a> {
    pub(super) p: &'a Program,
    pub(super) layout: &'a [RootParam],
    pub(super) stage: HwStage,
    defs: Vec<Def>,
    origins: Vec<Term>,
    rank: Vec<usize>,
}

impl<'a> Graph<'a> {
    pub(super) fn new(
        p: &'a Program,
        layout: &'a [RootParam],
        stage: HwStage,
    ) -> Result<Self, ShaderError> {
        let defined = p
            .inputs
            .iter()
            .map(|&(_, v)| v)
            .chain(p.blocks.iter().flat_map(|block| {
                let phis = block.phis.iter().map(|phi| phi.value);
                phis.chain(
                    block
                        .insts
                        .iter()
                        .flat_map(|inst| inst.writes.iter().map(|&(_, v)| v)),
                )
            }));
        let count = defined
            .filter(|&v| v != NONE)
            .map(|v| v.0 as usize + 1)
            .max()
            .unwrap_or(0);
        let mut defs = vec![Def::Unknown; count];
        let mut define = |v: Value, def: Def| {
            if let Some(slot) = defs.get_mut(v.0 as usize) {
                *slot = def;
            }
        };
        for &(reg, v) in &p.inputs {
            define(v, Def::Input(reg));
        }
        for (b, block) in p.blocks.iter().enumerate() {
            for (index, phi) in block.phis.iter().enumerate() {
                define(phi.value, Def::Phi { block: b, index });
            }
            for (i, inst) in block.insts.iter().enumerate() {
                for (slot, &(_, v)) in inst.writes.iter().enumerate() {
                    define(v, Def::Write { site: (b, i), slot });
                }
            }
        }
        let order = reverse_postorder(&p.blocks);
        let mut rank = vec![usize::MAX; p.blocks.len()];
        for (position, &b) in order.iter().enumerate() {
            rank[b] = position;
        }
        let mut graph = Graph {
            p,
            layout,
            stage,
            defs,
            origins: Vec::new(),
            rank,
        };
        graph.origins = graph.settle(&order)?;
        Ok(graph)
    }

    fn settle(&self, order: &[usize]) -> Result<Vec<Term>, ShaderError> {
        let count = self.defs.len();
        let mut copies: Vec<Option<Term>> = vec![None; count];
        for inst in self.p.blocks.iter().flat_map(|block| &block.insts) {
            let restored = if inst.name() == "v_readlane_b32" {
                self.restored(inst)
            } else {
                None
            };
            for (k, &(_, v)) in inst.writes.iter().enumerate() {
                if let Some(slot) = copies.get_mut(v.0 as usize) {
                    *slot = copied(inst, k).or(restored);
                }
            }
        }
        let mut known: Vec<Option<Term>> = vec![None; count];
        for &(_, v) in &self.p.inputs {
            if let Some(slot) = known.get_mut(v.0 as usize) {
                *slot = Some(Term::Val(v));
            }
        }
        let lookup = |known: &[Option<Term>], v: Value| known.get(v.0 as usize).copied().flatten();
        for _ in 0..ROUNDS {
            let mut changed = false;
            let mut learn = |known: &mut [Option<Term>], v: Value, term: Term| {
                if let Some(slot) = known.get_mut(v.0 as usize)
                    && *slot != Some(term)
                {
                    *slot = Some(term);
                    changed = true;
                }
            };
            for &b in order {
                let block = &self.p.blocks[b];
                for phi in &block.phis {
                    let mut agreed = None;
                    let mut split = false;
                    for &arg in &phi.args {
                        let Some(term) = lookup(&known, arg) else {
                            continue;
                        };
                        if term == Term::Val(phi.value) {
                            continue;
                        }
                        match agreed {
                            None => agreed = Some(term),
                            Some(first) => split |= first != term,
                        }
                    }
                    if let Some(first) = agreed {
                        let term = if split { Term::Val(phi.value) } else { first };
                        learn(&mut known, phi.value, term);
                    }
                }
                for inst in &block.insts {
                    for &(_, v) in &inst.writes {
                        let copy = copies.get(v.0 as usize).copied().flatten();
                        let term = match copy {
                            Some(Term::Imm(c)) => Some(Term::Imm(c)),
                            Some(Term::Val(from)) => lookup(&known, from),
                            None => Some(Term::Val(v)),
                        };
                        if let Some(term) = term {
                            learn(&mut known, v, term);
                        }
                    }
                }
            }
            if !changed {
                let settled = known.iter().enumerate();
                return Ok(settled
                    .map(|(i, t)| t.unwrap_or(Term::Val(Value(i as u32))))
                    .collect());
            }
        }
        Err(ShaderError::Unsupported {
            offset: 0,
            what: "copies that do not settle",
        })
    }

    fn restored(&self, inst: &Inst) -> Option<Term> {
        let Fields::Valu(f) = &inst.fields else {
            return None;
        };
        let [Operand::Vector { reg, .. }, lane] = f.src[..] else {
            return None;
        };
        let lane = self.lane_number(&lane)?;
        let saved = inst.read(Reg::V(reg))?;
        self.spilled(saved, lane, &mut Vec::new()).ok().flatten()
    }

    fn spilled(&self, mut v: Value, lane: u32, phis: &mut Vec<Value>) -> Result<Option<Term>, ()> {
        loop {
            if let Some((_, phi)) = self.phi(v) {
                if phis.contains(&v) {
                    return Ok(None);
                }
                phis.push(v);
                let mut found = None;
                for &arg in &phi.args {
                    if let Some(term) = self.spilled(arg, lane, phis)? {
                        match found {
                            None => found = Some(term),
                            Some(earlier) if earlier != term => return Err(()),
                            Some(_) => {}
                        }
                    }
                }
                return Ok(found);
            }
            let w = self
                .writer(v)
                .filter(|w| w.name() == "v_writelane_b32")
                .ok_or(())?;
            let Fields::Valu(f) = &w.inst.fields else {
                return Err(());
            };
            let (Some(Operand::Vector { reg, .. }), [saved, at]) = (f.dst, &f.src[..]) else {
                return Err(());
            };
            if self.lane_number(at).ok_or(())? != lane {
                v = w.inst.read(Reg::V(reg)).ok_or(())?;
                continue;
            }
            return match *saved {
                Operand::Scalar { code, .. } if code != NULL => w
                    .inst
                    .read(Reg::S(code))
                    .map(|s| Some(Term::Val(s)))
                    .ok_or(()),
                Operand::Literal(x) => Ok(Some(Term::Imm(x))),
                Operand::Const(c) => inline(c).map(|x| Some(Term::Imm(x))).ok_or(()),
                _ => Err(()),
            };
        }
    }

    fn lane_number(&self, op: &Operand) -> Option<u32> {
        let lane = match *op {
            Operand::Const(c) => inline(c)?,
            Operand::Literal(x) => x,
            _ => return None,
        };
        Some(lane & if self.p.wave64 { 63 } else { 31 })
    }

    fn def(&self, v: Value) -> Def {
        self.defs.get(v.0 as usize).copied().unwrap_or(Def::Unknown)
    }

    pub(super) fn origin(&self, v: Value) -> Term {
        self.origins
            .get(v.0 as usize)
            .copied()
            .unwrap_or(Term::Val(v))
    }

    pub(super) fn is_input(&self, v: Value) -> bool {
        matches!(self.def(v), Def::Input(_))
    }

    pub(super) fn input_reg(&self, v: Value) -> Option<Reg> {
        match self.def(v) {
            Def::Input(reg) => Some(reg),
            _ => None,
        }
    }

    pub(super) fn input_value(&self, reg: Reg) -> Option<Value> {
        self.p.inputs.iter().find(|e| e.0 == reg).map(|e| e.1)
    }

    pub(super) fn phi(&self, v: Value) -> Option<(usize, &'a Phi)> {
        let p: &'a Program = self.p;
        match self.def(v) {
            Def::Phi { block, index } => Some((block, &p.blocks[block].phis[index])),
            _ => None,
        }
    }

    pub(super) fn writer(&self, v: Value) -> Option<Writer<'a>> {
        match self.def(v) {
            Def::Write { site, slot } => Some(Writer {
                site,
                inst: self.inst(site),
                slot,
            }),
            _ => None,
        }
    }

    pub(super) fn inst(&self, (b, i): Site) -> &'a Inst {
        let p: &'a Program = self.p;
        &p.blocks[b].insts[i]
    }

    pub(super) fn block_of(&self, v: Value) -> Option<usize> {
        match self.def(v) {
            Def::Phi { block, .. } => Some(block),
            Def::Write { site, .. } => Some(site.0),
            Def::Unknown | Def::Input(_) => None,
        }
    }

    pub(super) fn in_vgpr(&self, v: Value) -> bool {
        let reg = match self.def(v) {
            Def::Input(reg) => reg,
            Def::Phi { block, index } => self.p.blocks[block].phis[index].reg,
            Def::Write { site, slot } => self.inst(site).writes[slot].0,
            Def::Unknown => return false,
        };
        matches!(reg, Reg::V(_))
    }

    pub(super) fn loop_header(&self, block: usize) -> bool {
        let rank = self.rank[block];
        self.p.blocks[block]
            .preds
            .iter()
            .any(|&q| self.rank[q] >= rank)
    }

    pub(super) fn param_of(&self, reg: Reg) -> Option<(usize, u32)> {
        let Reg::S(code) = reg else { return None };
        self.layout.iter().enumerate().find_map(|(index, param)| {
            let dword = i64::from(code) - i64::from(self.stage.user_sgpr(param.user_data));
            (0..i64::from(param.sgprs))
                .contains(&dword)
                .then_some((index, dword as u32))
        })
    }

    pub(super) fn input_param(&self, v: Value) -> Option<(usize, u32)> {
        self.input_reg(v).and_then(|reg| self.param_of(reg))
    }

    pub(super) fn term(&self, inst: &Inst, op: &Operand) -> Option<Term> {
        match *op {
            Operand::Scalar { code: NULL, .. } => Some(Term::Imm(0)),
            Operand::Scalar { code, .. } => inst.read(Reg::S(code)).map(|v| self.origin(v)),
            Operand::Const(c) => inline(c).map(Term::Imm),
            Operand::Literal(x) => Some(Term::Imm(x)),
            _ => None,
        }
    }

    pub(super) fn vector_term(&self, inst: &Inst, op: &Operand) -> Option<Term> {
        match *op {
            Operand::Vector { reg, .. } => inst.read(Reg::V(reg)).map(|v| self.vector_origin(v)),
            _ => self.term(inst, op),
        }
    }

    pub(super) fn vector_origin(&self, v: Value) -> Term {
        if let Some(w) = self.writer(v)
            && w.name() == "v_mov_b32"
            && let Fields::Valu(f) = &w.inst.fields
            && plain(f)
            && let Some(term) = f.src.first().and_then(|src| self.vector_term(w.inst, src))
        {
            return term;
        }
        self.origin(v)
    }

    pub(super) fn settled_lane(&self, v: Value, steps: usize) -> Term {
        let mut at = Term::Val(v);
        for _ in 0..steps {
            let Term::Val(x) = at else { break };
            let next = self.vector_origin(x);
            if next == at {
                break;
            }
            at = next;
        }
        at
    }

    pub(super) fn first_lane(&self, v: Value, strict: bool) -> Option<Value> {
        let w = self
            .writer(v)
            .filter(|w| w.name() == "v_readfirstlane_b32")?;
        let Fields::Valu(f) = &w.inst.fields else {
            return None;
        };
        if f.sdwa.is_some()
            || f.dpp.is_some()
            || (strict && (w.slot != 0 || f.abs != 0 || f.neg != 0))
        {
            return None;
        }
        match *f.src.first()? {
            Operand::Vector { reg, .. } => w.inst.read(Reg::V(reg)),
            _ => None,
        }
    }

    pub(super) fn pc_half(&self, v: Value, half: usize) -> bool {
        self.writer(v)
            .is_some_and(|w| w.name() == "s_getpc_b64" && w.slot == half)
    }

    pub(super) fn sop_terms(&self, inst: &Inst) -> Option<[Option<Term>; 2]> {
        let Fields::Sop { src, .. } = &inst.fields else {
            return None;
        };
        let term = |k: usize| src.get(k).and_then(|op| self.term(inst, op));
        Some([term(0), term(1)])
    }

    pub(super) fn sgpr_pair(&self, inst: &Inst, code: u8) -> Option<(Term, Term)> {
        let read = |c: u8| inst.read(Reg::S(c)).map(|v| self.origin(v));
        Some((read(code)?, read(code.checked_add(1)?)?))
    }

    pub(super) fn lane_copies(&self, x: Value) -> Option<Vec<Term>> {
        let mut stack = vec![x];
        let mut seen: Vec<Value> = Vec::new();
        let mut found = Vec::new();
        while let Some(v) = stack.pop() {
            if seen.contains(&v) {
                continue;
            }
            if seen.len() >= COPY_LIMIT {
                return None;
            }
            seen.push(v);
            if let Some((_, phi)) = self.phi(v) {
                stack.extend_from_slice(&phi.args);
                continue;
            }
            let Some(w) = self.writer(v) else { continue };
            if w.name().starts_with("global_load_") {
                return None;
            }
            let Fields::Valu(f) = &w.inst.fields else {
                continue;
            };
            let sources = match w.name() {
                "v_mov_b32" => 1,
                "v_cndmask_b32" => 2,
                _ => continue,
            };
            if !plain(f) {
                continue;
            }
            for op in f.src.iter().take(sources) {
                match *op {
                    Operand::Vector { reg, .. } => stack.extend(w.inst.read(Reg::V(reg))),
                    Operand::Scalar { code, .. } if code != NULL => {
                        found.extend(w.inst.read(Reg::S(code)).map(|s| self.origin(s)));
                    }
                    _ => {}
                }
            }
            if let Some(Operand::Vector { reg, .. }) = f.dst {
                stack.extend(w.inst.read(Reg::V(reg)));
            }
        }
        Some(found)
    }

    pub(super) fn input_based(&self, load: Site) -> bool {
        let inst = self.inst(load);
        let Fields::Smem {
            base: Operand::Scalar { code, .. },
            soffset: Operand::Scalar { code: NULL, .. },
            ..
        } = inst.fields
        else {
            return false;
        };
        let Some(mut v) = inst.read(Reg::S(code)) else {
            return false;
        };
        loop {
            if self.is_input(v) {
                return true;
            }
            match self.writer(v).and_then(|w| copied(w.inst, w.slot)) {
                Some(Term::Val(from)) => v = from,
                _ => return false,
            }
        }
    }
}

pub(super) fn plain(f: &Valu) -> bool {
    f.abs == 0 && f.neg == 0 && f.sdwa.is_none() && f.dpp.is_none()
}

pub(super) fn bare(f: &Valu) -> bool {
    plain(f) && !f.clamp && f.omod == 0
}

pub(super) fn sign_high(x: u32) -> u32 {
    if (x as i32) < 0 { u32::MAX } else { 0 }
}

pub(super) fn dword_of(inst: &Inst, op: &Operand, k: usize, wide: bool) -> Option<Term> {
    match *op {
        Operand::Scalar { code: NULL, .. } => Some(Term::Imm(0)),
        Operand::Scalar { code, .. } => {
            let reg = code.checked_add(u8::try_from(k).ok()?)?;
            inst.read(Reg::S(reg)).map(Term::Val)
        }
        Operand::Const(c) if !wide => inline(c).map(Term::Imm),
        Operand::Literal(x) if !wide => Some(Term::Imm(x)),
        Operand::Const(c @ 128..=208) => {
            inline(c).map(|x| Term::Imm(if k == 0 { x } else { sign_high(x) }))
        }
        _ => None,
    }
}

fn copied(inst: &Inst, k: usize) -> Option<Term> {
    let Fields::Sop { src, imm, .. } = &inst.fields else {
        return None;
    };
    match inst.name() {
        "s_movk_i32" => imm.map(|i| Term::Imm(i as i16 as i32 as u32)),
        "s_mov_b32" => dword_of(inst, src.first()?, k, false),
        "s_mov_b64" => dword_of(inst, src.first()?, k, true),
        name @ ("s_brev_b32" | "s_not_b32") => {
            let Operand::Const(c) = *src.first()? else {
                return None;
            };
            let x = inline(c)?;
            Some(Term::Imm(if name == "s_brev_b32" {
                x.reverse_bits()
            } else {
                !x
            }))
        }
        _ => None,
    }
}
