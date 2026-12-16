// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::HwStage;
use crate::RootType;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{Reg, Value};

use super::graph::{Graph, Term, plain};
use super::tracer::Tracer;
use super::{Address, CODE, MEMORY, RootIndexedView, Site};

const TWO_TERMS: &str = "an address with two computed terms";
const CONSTANT: &str = "a constant address";
const SGPR_WITHOUT_ROOT: &str = "an address in an SGPR that is no root parameter";
const PC_RELATIVE: &str = "an address relative to the program counter";
const LOADED: &str = "an address loaded from memory";
const FROM_PHI: &str = "an address from a phi";
const NOT_ROOT: &str = "an address not from a root parameter";
const UNTRACKED_HIGH: &str = "an address with an untracked high half";
const NO_HIGH_HALF: &str = "a root descriptor without its high half";
const NOT_ADDRESS: &str = "an address from a root parameter that is no address";
const NOT_SGPRS: &str = "an address not in SGPRs";
const UNKNOWN_OFFSET: &str = "an unknown offset operand";
const OFFSET_FROM_ROOT: &str = "an offset from a root parameter";
const GLOBAL_NOT_VGPRS: &str = "a global address not in VGPRs";
const GLOBAL: &str = "a global address";
pub(super) const GLOBAL_LOAD: &str = "a global load";

const READ_FROM_MEMORY: [&str; 5] = [NOT_ROOT, NOT_ADDRESS, SGPR_WITHOUT_ROOT, LOADED, FROM_PHI];

const CODE_DEPTH: u32 = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Sum {
    pub(super) base: Option<Value>,
    pub(super) constant: u32,
    pub(super) computed: Option<Value>,
}

impl Sum {
    fn based(v: Value) -> Sum {
        Sum {
            base: Some(v),
            ..Sum::default()
        }
    }

    fn computed(v: Value) -> Sum {
        Sum {
            computed: Some(v),
            ..Sum::default()
        }
    }

    fn constant(c: u32) -> Sum {
        Sum {
            constant: c,
            ..Sum::default()
        }
    }
}

impl Graph<'_> {
    pub(super) fn split(&self, term: Term, broadcast: bool) -> Sum {
        let v = match term {
            Term::Imm(c) => return Sum::constant(c),
            Term::Val(v) => v,
        };
        if let Some(reg) = self.input_reg(v) {
            let starts_param = self.param_of(reg).is_some_and(|(_, dword)| dword == 0);
            return if starts_param {
                Sum::based(v)
            } else {
                Sum::computed(v)
            };
        }
        if self.pc_half(v, 0) {
            return Sum::based(v);
        }
        if let Some(base) = self.code_join(v) {
            return Sum {
                base: Some(base),
                constant: 0,
                computed: Some(v),
            };
        }
        if let Some(lane) = self.first_lane(v, true) {
            let sum = self.split(self.vector_origin(lane), broadcast);
            return if sum.base.is_some() || !broadcast {
                sum
            } else {
                Sum::computed(v)
            };
        }
        if let Some([a, b]) = self.addends(v) {
            let (a, b) = (self.split(a, broadcast), self.split(b, broadcast));
            if (a.base.is_some() && b.base.is_some())
                || (a.computed.is_some() && b.computed.is_some())
            {
                return Sum::computed(v);
            }
            return Sum {
                base: a.base.or(b.base),
                constant: a.constant.wrapping_add(b.constant),
                computed: a.computed.or(b.computed),
            };
        }
        Sum::computed(v)
    }

    fn addends(&self, v: Value) -> Option<[Term; 2]> {
        let w = self.writer(v)?;
        match (w.name(), &w.inst.fields) {
            ("s_add_u32" | "s_add_i32", Fields::Sop { .. }) if w.slot == 0 => {
                let [a, b] = self.sop_terms(w.inst)?;
                Some([a?, b?])
            }
            ("v_add_co_u32" | "v_add_nc_u32", Fields::Valu(f))
                if plain(f) && matches!(w.reg(), Reg::V(_)) =>
            {
                let term = |k: usize| f.src.get(k).and_then(|op| self.vector_term(w.inst, op));
                Some([term(0)?, term(1)?])
            }
            _ => None,
        }
    }

    pub(super) fn code_join(&self, v: Value) -> Option<Value> {
        let (_, phi) = self.phi(v)?;
        let sides: Vec<Value> = phi
            .args
            .iter()
            .map(|&arg| self.vector_origin(arg).value())
            .collect::<Option<_>>()?;
        sides
            .into_iter()
            .filter(|&side| side != v)
            .find_map(|side| self.code_base(side, CODE_DEPTH))
    }

    fn code_base(&self, v: Value, depth: u32) -> Option<Value> {
        if self.pc_half(v, 0) {
            return Some(v);
        }
        if let Some(lane) = self.first_lane(v, true) {
            return self
                .vector_origin(lane)
                .value()
                .and_then(|x| self.code_base(x, depth));
        }
        if depth == 0 || self.phi(v).is_some() {
            return None;
        }
        self.addends(v)?
            .into_iter()
            .find_map(|t| t.value().and_then(|t| self.code_base(t, depth - 1)))
    }

    fn why_unbased(&self, computed: Option<Value>) -> &'static str {
        let Some(c) = computed else { return CONSTANT };
        if self.is_input(c) {
            return SGPR_WITHOUT_ROOT;
        }
        if self.counts_pc(c) {
            return PC_RELATIVE;
        }
        match self.writer(c) {
            Some(w) if w.name().starts_with("s_load_") => LOADED,
            Some(_) => NOT_ROOT,
            None => FROM_PHI,
        }
    }

    fn counts_pc(&self, v: Value) -> bool {
        let Some(w) = self.writer(v) else {
            return false;
        };
        if matches!(w.name(), "s_add_u32" | "s_add_i32")
            && w.slot == 0
            && let Some(terms) = self.sop_terms(w.inst)
        {
            return terms
                .into_iter()
                .flatten()
                .filter_map(Term::value)
                .any(|t| self.counts_pc(t));
        }
        w.name() == "s_getpc_b64"
    }

    fn addc_terms(&self, v: Value) -> Option<[Option<Term>; 2]> {
        let w = self
            .writer(v)
            .filter(|w| w.name() == "s_addc_u32" && w.slot == 0)?;
        self.sop_terms(w.inst)
    }

    fn carry_add_terms(&self, v: Value) -> Option<[Option<Term>; 2]> {
        let w = self.writer(v).filter(|w| w.name() == "v_add_co_ci_u32")?;
        let Fields::Valu(f) = &w.inst.fields else {
            return None;
        };
        let term = |k: usize| f.src.get(k).and_then(|op| self.vector_term(w.inst, op));
        Some([term(0), term(1)])
    }

    fn exact_high(&self, high: Term, expected: Term) -> bool {
        if high == expected {
            return true;
        }
        let zero = Some(Term::Imm(0));
        let want = Some(expected);
        high.value()
            .and_then(|h| self.addc_terms(h))
            .is_some_and(|[a, b]| (a == want && b == zero) || (a == zero && b == want))
    }

    fn carried_high(&self, high: Term, top: Value) -> bool {
        let Term::Val(h) = high else { return false };
        if h == top {
            return true;
        }
        if let Some((_, phi)) = self.phi(h) {
            return phi.args.iter().all(|&arg| {
                let side = self.vector_origin(arg);
                side == high
                    || self.stems_from_high(side, top)
                    || self.carried_by_vector_add(side, top)
            });
        }
        if let Some(lane) = self.first_lane(h, true) {
            return self.carried_high(self.vector_origin(lane), top);
        }
        let terms = self.addc_terms(h).or_else(|| self.carry_add_terms(h));
        terms.is_some_and(|terms| {
            terms
                .into_iter()
                .flatten()
                .any(|t| self.carried_high(t, top))
        })
    }

    fn stems_from_high(&self, side: Term, top: Value) -> bool {
        let Term::Val(v) = side else { return false };
        v == top
            || self
                .addc_terms(v)
                .is_some_and(|terms| terms.contains(&Some(Term::Val(top))))
            || self.code_high(v, CODE_DEPTH)
    }

    fn code_high(&self, v: Value, depth: u32) -> bool {
        if self.pc_half(v, 1) {
            return true;
        }
        depth > 0
            && self.addc_terms(v).is_some_and(|terms| {
                terms
                    .into_iter()
                    .flatten()
                    .filter_map(Term::value)
                    .any(|t| self.code_high(t, depth - 1))
            })
    }

    fn carried_by_vector_add(&self, side: Term, top: Value) -> bool {
        let Term::Val(mut v) = side else { return false };
        if let Some(lane) = self.first_lane(v, true) {
            match self.vector_origin(lane) {
                Term::Val(x) => v = x,
                Term::Imm(_) => return false,
            }
        }
        self.carry_add_terms(v).is_some_and(|terms| {
            terms
                .into_iter()
                .flatten()
                .any(|t| self.stems_from_high(t, top))
        })
    }

    pub(super) fn root_view(&self, address: Address, first: u8) -> Option<RootIndexedView> {
        let table = self
            .layout
            .get(address.param)
            .filter(|p| p.root == RootType::Table)?;
        let index = address.dynamic?;
        let (constant, shift) = self.shifted(index).unwrap_or((index, 0));
        let (param, dword) = self.input_param(constant)?;
        let constants = &self.layout[param];
        (constants.root == RootType::Constants).then_some(RootIndexedView {
            table_slot: table.slot,
            constant_slot: constants.slot,
            constant_dword: dword,
            byte_offset: address.offset.wrapping_add(4 * u32::from(first)),
            shift,
        })
    }

    fn shifted(&self, v: Value) -> Option<(Value, u8)> {
        let w = self
            .writer(v)
            .filter(|w| w.name() == "s_lshl_b32" && w.slot == 0)?;
        match self.sop_terms(w.inst)? {
            [Some(Term::Val(x)), Some(Term::Imm(s))] => Some((x, (s & 31) as u8)),
            _ => None,
        }
    }
}

impl Tracer<'_> {
    pub(super) fn resolve(
        &mut self,
        low: Term,
        high: Term,
        extra: Sum,
    ) -> Result<Address, &'static str> {
        let g = self.g;
        let high = match self.live(high) {
            live @ Term::Imm(_) => live,
            live @ Term::Val(v) if g.is_input(v) => live,
            _ => high,
        };
        let sum = g.split(low, self.first_lane);
        if sum.computed.is_some() && extra.computed.is_some() {
            return Err(TWO_TERMS);
        }
        let dynamic = sum.computed.or(extra.computed);
        let constant = sum.constant.wrapping_add(extra.constant);
        let Some(base) = sum.base else {
            return Err(g.why_unbased(sum.computed));
        };
        if let Some(pc) = g
            .writer(base)
            .filter(|w| w.name() == "s_getpc_b64" && w.slot == 0)
        {
            let top = pc.inst.writes.get(1).map(|w| w.1);
            if !top
                .is_some_and(|top| g.exact_high(high, Term::Val(top)) || g.carried_high(high, top))
            {
                return Err(UNTRACKED_HIGH);
            }
            let start = if sum.computed.is_some_and(|c| g.code_join(c).is_some()) {
                0
            } else {
                (pc.inst.machine.offset as u32).wrapping_add(4)
            };
            return Ok(Address {
                param: CODE,
                offset: start.wrapping_add(constant),
                dynamic,
            });
        }
        let Some((param, _)) = g.input_param(base) else {
            return Err(NOT_ROOT);
        };
        let root = &g.layout[param];
        let expected = match root.root {
            RootType::Table | RootType::ResourceHeap | RootType::SamplerHeap => Term::Imm(0),
            RootType::Descriptor => {
                let reg = Reg::S(g.stage.user_sgpr(root.user_data).wrapping_add(1));
                Term::Val(g.input_value(reg).ok_or(NO_HIGH_HALF)?)
            }
            _ => return Err(NOT_ADDRESS),
        };
        let carried = dynamic.is_some()
            && expected
                .value()
                .is_some_and(|top| g.carried_high(high, top));
        if !g.exact_high(high, expected) && !carried {
            return Err(UNTRACKED_HIGH);
        }
        Ok(Address {
            param,
            offset: constant,
            dynamic,
        })
    }

    pub(super) fn scalar_address(&mut self, site: Site) -> Result<Address, &'static str> {
        let g = self.g;
        let inst = g.inst(site);
        let Fields::Smem {
            base: Operand::Scalar { code, .. },
            offset,
            soffset,
            ..
        } = &inst.fields
        else {
            return Err(NOT_SGPRS);
        };
        let (low, high) = g.sgpr_pair(inst, *code).ok_or(NOT_SGPRS)?;
        let mut extra = g.split(
            g.term(inst, soffset).ok_or(UNKNOWN_OFFSET)?,
            self.first_lane,
        );
        if extra.base.is_some() {
            return Err(OFFSET_FROM_ROOT);
        }
        extra.constant = extra.constant.wrapping_add(*offset as u32);
        self.resolve(low, high, extra)
    }

    pub(super) fn global_address(&mut self, site: Site) -> Result<Address, &'static str> {
        let g = self.g;
        let inst = g.inst(site);
        let Fields::Flat {
            addr,
            saddr,
            offset,
            ..
        } = &inst.fields
        else {
            return Err(GLOBAL_LOAD);
        };
        let Some(Operand::Vector { reg, .. }) = *addr else {
            return Err(GLOBAL_NOT_VGPRS);
        };
        let immediate = i32::from(*offset) as u32;
        match *saddr {
            Some(Operand::Scalar { code, .. }) if code != NULL => {
                let (low, high) = g.sgpr_pair(inst, code).ok_or(NOT_SGPRS)?;
                let lane = inst.read(Reg::V(reg)).ok_or(GLOBAL)?;
                let mut extra = g.split(g.vector_origin(lane), self.first_lane);
                if extra.base.is_some() {
                    return Err(OFFSET_FROM_ROOT);
                }
                extra.constant = extra.constant.wrapping_add(immediate);
                self.resolve(low, high, extra)
            }
            _ => {
                let read = |r: u8| inst.read(Reg::V(r)).map(|v| g.vector_origin(v));
                let (Some(low), Some(high)) = (read(reg), reg.checked_add(1).and_then(read)) else {
                    return Err(GLOBAL);
                };
                self.resolve(low, high, Sum::constant(immediate))
            }
        }
    }

    pub(super) fn or_memory(
        &self,
        found: Result<Address, &'static str>,
    ) -> Result<Address, &'static str> {
        match found {
            Err(why) if self.g.stage == HwStage::Cs && READ_FROM_MEMORY.contains(&why) => {
                Ok(Address {
                    param: MEMORY,
                    offset: 0,
                    dynamic: None,
                })
            }
            found => found,
        }
    }
}
