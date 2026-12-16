// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Phi, Reg, Value};
use crate::structure::Bool;

use super::descriptor::{IN_LOOP, Join, SEVERAL_BLOCKS, Scope};
use super::graph::{Graph, Term, bare, plain};
use super::tracer::{Fact, Tracer};
use super::{Site, Source};

const KEEP_OLD: &str = "a per-lane descriptor written where some lanes may keep the old one";
const NOT_LINED_UP: &str = "a descriptor read from the first lane of loads that do not line up";
const SEVERAL_MASKS: &str = "a descriptor chosen per lane by several masks";
const LOOP_HEADER: &str = "a descriptor read from the first lane of a phi at a loop header";
const NO_PATHS: &str = "a descriptor read from the first lane of a phi, without the lanes' paths";
const PARTLY_JOINED: &str = "a descriptor partly joined by control flow";
const OF_INPUT: &str = "a descriptor read from the first lane of an input VGPR";
const OF_PHI: &str = "a descriptor read from the first lane of a phi";
const OF_LDS: &str = "a descriptor read from the first lane of an LDS read";
const OF_BUFFER: &str = "a descriptor read from the first lane of a buffer load";
const OF_LOAD: &str = "a descriptor read from the first lane of a partial or mixed load";
const OF_COMPUTED: &str = "a descriptor read from the first lane of computed VGPRs";

const FOLLOW_STEPS: usize = 16;

#[derive(Debug, Clone, Copy)]
struct LanePick {
    site: Site,
    mask: Value,
    set: Term,
    clear: Term,
}

impl Graph<'_> {
    fn lane_read(&self, inst: &Inst, op: &Operand) -> Option<Term> {
        match *op {
            Operand::Vector { reg, .. } => inst.read(Reg::V(reg)).map(Term::Val),
            _ => self.term(inst, op),
        }
    }

    fn lane_step(&self, at: Term) -> Term {
        let Term::Val(v) = at else { return at };
        if let Some(w) = self.writer(v)
            && w.name() == "v_mov_b32"
            && let Fields::Valu(f) = &w.inst.fields
            && plain(f)
            && let Some(read) = f.src.first().and_then(|op| self.lane_read(w.inst, op))
        {
            return read;
        }
        self.origin(v)
    }

    fn lane_pick(&self, v: Value) -> Option<LanePick> {
        let w = self.writer(v).filter(|w| w.name() == "v_cndmask_b32")?;
        let Fields::Valu(f) = &w.inst.fields else {
            return None;
        };
        if !bare(f) || !matches!(w.reg(), Reg::V(_)) {
            return None;
        }
        let [clear, set, Operand::Scalar { code, .. }] = f.src[..] else {
            return None;
        };
        Some(LanePick {
            site: w.site,
            mask: w.inst.read(Reg::S(code))?,
            set: self.lane_read(w.inst, &set)?,
            clear: self.lane_read(w.inst, &clear)?,
        })
    }

    fn lane_load(&self, v: Value) -> Option<(Site, usize)> {
        let w = self
            .writer(v)
            .filter(|w| w.name().starts_with("global_load_dword"))?;
        let vgprs = w
            .inst
            .writes
            .iter()
            .filter(|&&(reg, _)| matches!(reg, Reg::V(_)));
        let rank = vgprs.map(|&(_, x)| x).position(|x| x == v)?;
        Some((w.site, rank))
    }

    fn reached_from(&self, block: usize) -> Vec<bool> {
        let mut seen = vec![false; self.p.blocks.len()];
        let mut stack = self.p.blocks[block].exit.successors();
        while let Some(b) = stack.pop() {
            if !std::mem::replace(&mut seen[b], true) {
                stack.extend(self.p.blocks[b].exit.successors());
            }
        }
        seen
    }

    fn why_per_lane(&self, v: Value) -> &'static str {
        if self.is_input(v) {
            return OF_INPUT;
        }
        let Some(w) = self.writer(v) else {
            return OF_PHI;
        };
        let name = w.name();
        if name.starts_with("ds_read") {
            OF_LDS
        } else if name.starts_with("buffer_load") {
            OF_BUFFER
        } else if name.starts_with("global_load") || name.starts_with("flat_load") {
            OF_LOAD
        } else {
            OF_COMPUTED
        }
    }
}

impl Tracer<'_> {
    pub(super) fn copied_per_lane(&mut self, dwords: &[Term]) -> Option<Source> {
        let g = self.g;
        let mut first: Option<usize> = None;
        let mut loads: Vec<Site> = Vec::new();
        for (k, dword) in dwords.iter().enumerate() {
            let held = g.first_lane(dword.value()?, true)?;
            let mut loaded = false;
            for copy in g.lane_copies(held)? {
                let Some(w) = copy.value().and_then(|v| g.writer(v)) else {
                    continue;
                };
                if !w.name().starts_with("s_load_") {
                    continue;
                }
                let start = w.slot.checked_sub(k)?;
                if *first.get_or_insert(start) != start {
                    return None;
                }
                if !loads.contains(&w.site) {
                    loads.push(w.site);
                }
                loaded = true;
            }
            if !loaded {
                return None;
            }
        }
        let first = first?;
        let address = self
            .scalar_address(loads[0])
            .ok()
            .filter(|a| a.dynamic.is_none())?;
        for &load in &loads[1..] {
            if self.scalar_address(load) != Ok(address) {
                return None;
            }
        }
        loads.sort_unstable();
        let load = loads.iter().copied().find(|&l| g.input_based(l))?;
        self.copied.extend_from_slice(&loads);
        Some(Source::Loaded {
            load,
            first: first as u8,
        })
    }

    pub(super) fn classify_lanes(
        &mut self,
        dwords: &[Term],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        let mut held = Vec::with_capacity(dwords.len());
        for &dword in dwords {
            held.push(self.follow(dword, &scope.facts)?);
        }
        let g = self.g;
        let Some(first) = held
            .iter()
            .find_map(|t| t.value().filter(|&v| g.in_vgpr(v)))
        else {
            return self.classify(&held, scope);
        };
        if let Some(found) = self.fetched(&held, &scope.facts) {
            return found;
        }
        if let Some(found) = self.picked(&held, scope) {
            return found;
        }
        if let Some(found) = self.joined(&held, scope) {
            return found;
        }
        Err(g.why_per_lane(first))
    }

    fn follow(&mut self, dword: Term, facts: &[Fact]) -> Result<Term, &'static str> {
        let g = self.g;
        let mut at = dword;
        for _ in 0..FOLLOW_STEPS {
            let next = g.lane_step(at);
            if next == at {
                break;
            }
            if let Term::Val(v) = at
                && g.in_vgpr(v)
                && let Some(w) = g.writer(v)
                && !self.everywhere(w.site, facts)
            {
                return Err(KEEP_OLD);
            }
            at = next;
        }
        Ok(at)
    }

    fn fetched(&mut self, dwords: &[Term], facts: &[Fact]) -> Option<Result<Source, &'static str>> {
        let g = self.g;
        let parts: Vec<(Site, usize)> = dwords
            .iter()
            .map(|d| d.value().and_then(|v| g.lane_load(v)))
            .collect::<Option<_>>()?;
        let &(load, first) = parts.first()?;
        Some(self.line_up(load, first, &parts, facts))
    }

    fn line_up(
        &mut self,
        load: Site,
        first: usize,
        parts: &[(Site, usize)],
        facts: &[Fact],
    ) -> Result<Source, &'static str> {
        let start = self.global_address(load)?;
        for (i, &(site, rank)) in parts.iter().enumerate() {
            if !self.everywhere(site, facts) {
                return Err(KEEP_OLD);
            }
            let wanted = start.offset.wrapping_add(4 * (first + i) as u32);
            let lined = self.global_address(site).is_ok_and(|a| {
                a.param == start.param
                    && a.dynamic == start.dynamic
                    && a.offset.wrapping_add(4 * rank as u32) == wanted
            });
            if !lined {
                return Err(NOT_LINED_UP);
            }
        }
        Ok(Source::Fetched {
            load,
            first: first as u8,
        })
    }

    fn picked(
        &mut self,
        dwords: &[Term],
        scope: &mut Scope,
    ) -> Option<Result<Source, &'static str>> {
        let g = self.g;
        let picks: Vec<Option<LanePick>> = dwords
            .iter()
            .map(|d| d.value().and_then(|v| g.lane_pick(v)))
            .collect();
        let mask = picks.iter().flatten().next()?.mask;
        Some(self.pick_per_lane(mask, dwords, &picks, scope))
    }

    fn pick_per_lane(
        &mut self,
        mask: Value,
        dwords: &[Term],
        picks: &[Option<LanePick>],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        if picks.iter().flatten().any(|p| p.mask != mask) {
            return Err(SEVERAL_MASKS);
        }
        for pick in picks.iter().flatten() {
            if !self.everywhere(pick.site, &scope.facts) {
                return Err(KEEP_OLD);
            }
        }
        scope.push(Join::Choice)?;
        let bit = self.lanes.and_then(|lanes| lanes.masks.get(&mask).copied());
        let set = self.pick_side(true, bit, dwords, picks, scope);
        let clear = self.pick_side(false, bit, dwords, picks, scope);
        scope.pop();
        Ok(Source::Lanes {
            mask,
            args: vec![set?, clear?],
        })
    }

    fn pick_side(
        &mut self,
        set: bool,
        bit: Option<Bool>,
        dwords: &[Term],
        picks: &[Option<LanePick>],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        let side: Vec<Term> = dwords
            .iter()
            .zip(picks)
            .map(|(&d, p)| p.map_or(d, |p| if set { p.set } else { p.clear }))
            .collect();
        if let Some(bit) = bit {
            scope.facts.push((bit, set));
        }
        let found = self.classify_lanes(&side, scope);
        if bit.is_some() {
            scope.facts.pop();
        }
        found
    }

    fn joined(
        &mut self,
        dwords: &[Term],
        scope: &mut Scope,
    ) -> Option<Result<Source, &'static str>> {
        let g = self.g;
        let phis: Vec<Option<(usize, &Phi)>> = dwords
            .iter()
            .map(|d| d.value().and_then(|v| g.phi(v)))
            .collect();
        let &(block, _) = phis.iter().flatten().next()?;
        Some(self.join_lanes(block, dwords, &phis, scope))
    }

    fn join_lanes(
        &mut self,
        block: usize,
        dwords: &[Term],
        phis: &[Option<(usize, &Phi)>],
        scope: &mut Scope,
    ) -> Result<Source, &'static str> {
        let g = self.g;
        if phis.iter().flatten().any(|&(b, _)| b != block) {
            return Err(SEVERAL_BLOCKS);
        }
        if scope.inside(block) {
            return Err(IN_LOOP);
        }
        if g.loop_header(block) {
            return Err(LOOP_HEADER);
        }
        if self.lanes.is_none() {
            return Err(NO_PATHS);
        }
        let after = g.reached_from(block);
        let partly = dwords.iter().zip(phis).any(|(d, phi)| {
            phi.is_none()
                && d.value()
                    .and_then(|v| g.writer(v))
                    .is_some_and(|w| w.site.0 == block || after[w.site.0])
        });
        if partly {
            return Err(PARTLY_JOINED);
        }
        scope.push(Join::Block(block))?;
        let preds = &g.p.blocks[block].preds;
        let mut args = Vec::with_capacity(preds.len());
        for (j, &q) in preds.iter().enumerate() {
            let depth = scope.facts.len();
            self.push_edge(&mut scope.facts, q, block);
            let arg = if self.meet(&scope.facts) {
                let edge: Vec<Term> = dwords
                    .iter()
                    .zip(phis)
                    .map(|(&d, phi)| phi.map_or(d, |(_, phi)| Term::Val(phi.args[j])))
                    .collect();
                match self.classify_lanes(&edge, scope) {
                    Ok(source) => Some(source),
                    Err(why) => {
                        scope.facts.truncate(depth);
                        scope.pop();
                        return Err(why);
                    }
                }
            } else {
                None
            };
            scope.facts.truncate(depth);
            args.push(arg);
        }
        scope.pop();
        Ok(Source::LanePhi { block, args })
    }
}
