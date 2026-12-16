// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::gfx10::{Fields, Operand};
use crate::ir::{Phi, Reg, Value};

use super::address::Sum;
use super::graph::{Graph, Term, dword_of};
use super::tracer::{Fact, Tracer};
use super::{Site, Source};

pub(super) const SEVERAL_BLOCKS: &str = "a descriptor joined in several blocks";
pub(super) const IN_LOOP: &str = "a descriptor that changes in a loop";
const TOO_OFTEN: &str = "a descriptor joined too often";
const NOT_SGPRS: &str = "a descriptor not in SGPRs";
const SEVERAL_CONDITIONS: &str = "a descriptor chosen by several conditions";
const PARTLY_FIRST_LANE: &str = "a descriptor partly read from the first lane";
const CHANGED: &str = "a descriptor changed after loading";
const NEITHER: &str = "a descriptor neither loaded nor built";

const MAX_JOINS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Join {
    Block(usize),
    Choice,
}

pub(super) struct Scope {
    pub(super) facts: Vec<Fact>,
    pub(super) joins: Vec<Join>,
}

impl Scope {
    pub(super) fn push(&mut self, join: Join) -> Result<(), &'static str> {
        if self.joins.len() >= MAX_JOINS {
            return Err(TOO_OFTEN);
        }
        self.joins.push(join);
        Ok(())
    }

    pub(super) fn pop(&mut self) {
        self.joins.pop();
    }

    pub(super) fn inside(&self, block: usize) -> bool {
        self.joins.contains(&Join::Block(block))
    }
}

#[derive(Debug, Clone, Copy)]
struct Choice {
    scc: Value,
    set: Term,
    clear: Term,
}

impl Graph<'_> {
    fn choice(&self, v: Value) -> Option<Choice> {
        let w = self.writer(v)?;
        let (keeps, wide) = match w.name() {
            "s_cselect_b32" => (false, false),
            "s_cselect_b64" => (false, true),
            "s_cmov_b32" => (true, false),
            "s_cmov_b64" => (true, true),
            _ => return None,
        };
        let Fields::Sop { dst, src, .. } = &w.inst.fields else {
            return None;
        };
        let read = |op: &Operand| match dword_of(w.inst, op, w.slot, wide)? {
            Term::Val(x) => Some(self.origin(x)),
            constant => Some(constant),
        };
        let set = read(src.first()?)?;
        let clear = if keeps {
            read(dst.as_ref()?)?
        } else {
            read(src.get(1)?)?
        };
        let scc = w.inst.read(Reg::Scc)?;
        Some(Choice { scc, set, clear })
    }

    fn bits_set(&self, v: Value) -> Option<(Term, u32)> {
        let w = self.writer(v).filter(|w| w.slot == 0)?;
        match w.name() {
            "s_or_b32" => match self.sop_terms(w.inst)? {
                [Some(rest), Some(Term::Imm(bits))] | [Some(Term::Imm(bits)), Some(rest)] => {
                    Some((rest, bits))
                }
                _ => None,
            },
            "s_bitset1_b32" => {
                let Fields::Sop {
                    dst: Some(Operand::Scalar { code, .. }),
                    src,
                    ..
                } = &w.inst.fields
                else {
                    return None;
                };
                let Term::Imm(bit) = self.term(w.inst, src.first()?)? else {
                    return None;
                };
                let old = w.inst.read(Reg::S(*code))?;
                Some((self.origin(old), 1 << (bit & 31)))
            }
            _ => None,
        }
    }

    fn whole_load(&self, dwords: &[Term]) -> Option<Source> {
        let w = self.writer(dwords.first()?.value()?)?;
        if !w.name().starts_with("s_load_") {
            return None;
        }
        let first = w.slot;
        let whole = dwords.iter().enumerate().all(|(k, &d)| {
            w.inst
                .writes
                .get(first + k)
                .is_some_and(|&(_, v)| d == Term::Val(v))
        });
        whole.then_some(Source::Loaded {
            load: w.site,
            first: first as u8,
        })
    }
}

impl Tracer<'_> {
    pub(super) fn operand_dwords(
        &self,
        site: Site,
        op: &Operand,
    ) -> Result<Vec<Term>, &'static str> {
        let Operand::Scalar { code, dwords } = *op else {
            return Err(NOT_SGPRS);
        };
        let g = self.g;
        let inst = g.inst(site);
        (0..dwords)
            .map(|k| {
                let reg = code.checked_add(k).ok_or(NOT_SGPRS)?;
                inst.read(Reg::S(reg)).map(|v| g.origin(v)).ok_or(NOT_SGPRS)
            })
            .collect()
    }

    pub(super) fn trace_descriptor(
        &mut self,
        site: Site,
        op: &Operand,
    ) -> Result<Source, &'static str> {
        let dwords = self.operand_dwords(site, op)?;
        let mut scope = Scope {
            facts: self.entry_facts(),
            joins: Vec::new(),
        };
        self.classify(&dwords, &mut scope)
    }

    pub(super) fn classify(
        &mut self,
        dwords: &[Term],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        let g = self.g;
        let phis: Vec<Option<(usize, &Phi)>> = dwords
            .iter()
            .map(|d| d.value().and_then(|v| g.phi(v)))
            .collect();
        if let Some(&(block, _)) = phis.iter().flatten().next() {
            return self.join_paths(block, dwords, &phis, scope);
        }
        let choices: Vec<Option<Choice>> = dwords
            .iter()
            .map(|d| d.value().and_then(|v| g.choice(v)))
            .collect();
        if let Some(first) = choices.iter().flatten().next() {
            return self.choose(first.scc, dwords, &choices, scope);
        }
        let broadcasts: Vec<Option<Value>> = dwords
            .iter()
            .map(|d| d.value().and_then(|v| g.first_lane(v, false)))
            .collect();
        if broadcasts.iter().all(Option::is_some) {
            if let Some(source) = self.copied_per_lane(dwords) {
                return Ok(source);
            }
            let per_lane: Vec<Term> = broadcasts.into_iter().flatten().map(Term::Val).collect();
            return self.classify_lanes(&per_lane, scope);
        }
        if broadcasts.iter().any(Option::is_some) {
            return Err(PARTLY_FIRST_LANE);
        }
        let constants: Option<Vec<u32>> = dwords
            .iter()
            .map(|d| match *d {
                Term::Imm(c) => Some(c),
                Term::Val(_) => None,
            })
            .collect();
        if let Some(words) = constants {
            return Ok(Source::Constant(words));
        }
        if let Some(source) = g.whole_load(dwords) {
            return Ok(source);
        }
        if let Some(built) = self.built(dwords) {
            return built;
        }
        let loaded = |d: &Term| {
            d.value()
                .and_then(|v| g.writer(v))
                .is_some_and(|w| w.name().starts_with("s_load_"))
        };
        Err(if dwords.iter().any(loaded) {
            CHANGED
        } else {
            NEITHER
        })
    }

    fn join_paths(
        &mut self,
        block: usize,
        dwords: &[Term],
        phis: &[Option<(usize, &Phi)>],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        if phis.iter().flatten().any(|&(b, _)| b != block) {
            return Err(SEVERAL_BLOCKS);
        }
        if scope.inside(block) {
            return Err(IN_LOOP);
        }
        scope.push(Join::Block(block))?;
        let found = self.join_edges(block, dwords, phis, scope);
        scope.pop();
        found
    }

    fn join_edges(
        &mut self,
        block: usize,
        dwords: &[Term],
        phis: &[Option<(usize, &Phi)>],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        let g = self.g;
        let edge = |j: usize| -> Vec<Term> {
            let through = |(&d, phi): (&Term, &Option<(usize, &Phi)>)| {
                phi.map_or(d, |(_, phi)| g.origin(phi.args[j]))
            };
            dwords.iter().zip(phis).map(through).collect()
        };
        let edges = g.p.blocks[block].preds.len();
        let mut args = Vec::with_capacity(edges);
        for j in 0..edges {
            match self.classify(&edge(j), scope) {
                Ok(source) => args.push(source),
                Err(why) => {
                    let only = match self.unique_edge(block, &scope.facts) {
                        Some(j) => Some(j),
                        None => self.unique_edge_under_exec(block, &scope.facts),
                    };
                    if let Some(j) = only
                        && let Ok(source) = self.classify(&edge(j), scope)
                        && self.rebuildable(&source)
                    {
                        return Ok(source);
                    }
                    return Err(why);
                }
            }
        }
        Ok(Source::Phi { block, args })
    }

    fn choose(
        &mut self,
        scc: Value,
        dwords: &[Term],
        choices: &[Option<Choice>],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        if choices.iter().flatten().any(|c| c.scc != scc) {
            return Err(SEVERAL_CONDITIONS);
        }
        scope.push(Join::Choice)?;
        let side = |set: bool| -> Vec<Term> {
            let pick = |(&d, c): (&Term, &Option<Choice>)| {
                c.map_or(d, |c| if set { c.set } else { c.clear })
            };
            dwords.iter().zip(choices).map(pick).collect()
        };
        let set = self.classify(&side(true), scope);
        let clear = self.classify(&side(false), scope);
        scope.pop();
        Ok(Source::Select {
            scc,
            args: vec![set?, clear?],
        })
    }

    fn built(&mut self, dwords: &[Term]) -> Option<Result<Source, &'static str>> {
        let &[low, high, Term::Imm(word2), Term::Imm(word3)] = dwords else {
            return None;
        };
        let (mut high, mut bits) = (high, 0);
        while let Term::Val(v) = high
            && let Some((rest, set)) = self.g.bits_set(v)
        {
            bits |= set;
            high = rest;
        }
        let address = self.resolve(low, high, Sum::default());
        Some(address.map(|address| Source::Built {
            address,
            bits,
            words: [word2, word3],
        }))
    }

    fn rebuildable(&mut self, source: &Source) -> bool {
        match *source {
            Source::Constant(_) => true,
            Source::Built { address, .. } => address.dynamic.is_none(),
            Source::Loaded { load, .. } => {
                self.scalar_address(load).is_ok_and(|a| a.dynamic.is_none())
            }
            _ => false,
        }
    }
}
