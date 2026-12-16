// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use super::route::{self, Fetch, Route};
use super::symbol::{self, Symbol};
use super::{Op, Shape};
use crate::gfx10::{Dpp, Fields, NULL, Operand, Valu};
use crate::ir::{EXEC, Inst, Reg, Value};
use crate::resource::inline;

const MOST_LANES: usize = 64;

const DWORD_LANES: u64 = 0xFFFF_FFFF;

type LaneSymbols = [Symbol; MOST_LANES];

#[derive(Debug, Clone, Copy)]
enum Lanes {
    Same(Symbol),
    Stored(usize),
}

#[derive(Debug, Clone, Copy)]
enum Recorded {
    Vector(Lanes),
    Scalar(Symbol),
}

struct Run {
    width: usize,
    all: u64,
    exec: u64,
    recorded: HashMap<Value, Recorded>,
    stored: Vec<Symbol>,
    derived_masks: HashSet<Value>,
}

pub(super) fn simulate(wave64: bool, body: &[Inst], saved: Value) -> HashMap<Value, Shape> {
    let width = if wave64 { 64 } else { 32 };
    let all = u64::MAX >> (MOST_LANES - width);
    let mut run = Run {
        width,
        all,
        exec: all,
        recorded: HashMap::new(),
        stored: Vec::new(),
        derived_masks: HashSet::from([saved]),
    };
    for inst in body {
        if run.step(inst).is_break() {
            break;
        }
    }
    run.collect_shapes()
}

impl Run {
    fn step(&mut self, inst: &Inst) -> ControlFlow<()> {
        if inst.write(Reg::S(EXEC)).is_some() {
            return self.move_exec(inst, false);
        }
        if inst.write(Reg::S(EXEC + 1)).is_some() {
            return self.move_exec(inst, true);
        }
        match &inst.fields {
            Fields::Sop { dst, src, .. } => self.step_scalar(inst, *dst, src),
            Fields::Valu(v) => self.step_vector(inst, v),
            _ => {
                for &(_, w) in &inst.writes {
                    self.record_unknown_lanes(w);
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn move_exec(&mut self, inst: &Inst, high: bool) -> ControlFlow<()> {
        let name = inst.name();
        let Some(k) = read_exec_constant(inst, name) else {
            return ControlFlow::Break(());
        };
        let exec = if high {
            (self.exec & DWORD_LANES) | ((k & DWORD_LANES) << 32)
        } else if name == "s_mov_b64" {
            k
        } else {
            (self.exec & !DWORD_LANES) | (k & DWORD_LANES)
        };
        self.exec = exec & self.all;
        ControlFlow::Continue(())
    }

    fn step_scalar(&mut self, inst: &Inst, dst: Option<Operand>, src: &[Operand]) {
        let name = inst.name();
        if name.starts_with("s_and_b")
            && src.iter().any(|o| self.is_derived_mask(inst, o))
            && let Some(&(_, mask)) = inst.writes.iter().find(|(reg, _)| matches!(reg, Reg::S(_)))
        {
            self.derived_masks.insert(mask);
        }
        if name == "s_mov_b32"
            && let Some(Operand::Scalar { code, .. }) = dst
            && code != NULL
            && let Some(w) = inst.write(Reg::S(code))
            && let Some(from) = src.first()
        {
            let copied = self.read_uniform_operand(inst, from);
            self.recorded.insert(w, Recorded::Scalar(copied));
        }
        for &(_, w) in &inst.writes {
            self.recorded
                .entry(w)
                .or_insert(Recorded::Scalar(Symbol::Unknown));
        }
    }

    fn is_derived_mask(&self, inst: &Inst, o: &Operand) -> bool {
        let Operand::Scalar { code, .. } = *o else {
            return false;
        };
        inst.read(Reg::S(code))
            .is_some_and(|mask| self.derived_masks.contains(&mask))
    }

    fn step_vector(&mut self, inst: &Inst, v: &Valu) {
        let name = inst.name();
        if name == "v_readlane_b32" {
            self.read_lane(inst, v);
            return;
        }
        let modified = v.abs != 0 || v.neg != 0 || v.clamp || v.omod != 0 || v.sdwa.is_some();
        if name == "v_add_f64"
            && !modified
            && v.dpp.is_none()
            && let Some(Operand::Vector { reg, .. }) = v.dst
            && let Some(lo) = inst.write(Reg::V(reg))
            && let Some(hi) = reg.checked_add(1).and_then(|next| inst.write(Reg::V(next)))
        {
            self.add_doubles(inst, v, reg, [lo, hi]);
            return;
        }
        self.step_lanes(inst, v, name, modified);
    }

    fn read_lane(&mut self, inst: &Inst, v: &Valu) {
        let Some(Operand::Scalar { code, .. }) = v.dst else {
            return;
        };
        let [from, selector, ..] = v.src.as_slice() else {
            return;
        };
        let Some(w) = inst.write(Reg::S(code)) else {
            return;
        };
        let read = match read_number(Some(selector)) {
            Some(lane) => self.lane_of(self.read_operand(inst, from), lane as usize % self.width),
            None => Symbol::Unknown,
        };
        self.recorded.insert(w, Recorded::Scalar(read));
    }

    fn add_doubles(&mut self, inst: &Inst, v: &Valu, dst: u8, written: [Value; 2]) {
        let pair = |i: usize| v.src.get(i).and_then(|o| self.read_pair(inst, o));
        let (Some(a), Some(b)) = (pair(0), pair(1)) else {
            for w in written {
                self.record_unknown_lanes(w);
            }
            return;
        };
        let old = [Reg::V(dst), Reg::V(dst + 1)].map(|reg| self.read_vector(inst.read(reg)));
        let mut lo: LaneSymbols = [Symbol::Unknown; MOST_LANES];
        let mut hi: LaneSymbols = [Symbol::Unknown; MOST_LANES];
        for lane in 0..self.width {
            if (self.exec >> lane) & 1 == 0 {
                lo[lane] = self.lane_of(old[0], lane);
                hi[lane] = self.lane_of(old[1], lane);
                continue;
            }
            let x = symbol::read_double(self.lane_of(a[0], lane), self.lane_of(a[1], lane));
            let y = symbol::read_double(self.lane_of(b[0], lane), self.lane_of(b[1], lane));
            if let Some(sum) = x.zip(y).and_then(|(x, y)| symbol::sum_doubles(x, y)) {
                lo[lane] = Symbol::Double { sum, high: false };
                hi[lane] = Symbol::Double { sum, high: true };
            }
        }
        self.record_lanes(written[0], &lo);
        self.record_lanes(written[1], &hi);
    }

    fn read_pair(&self, inst: &Inst, o: &Operand) -> Option<[Lanes; 2]> {
        match *o {
            Operand::Vector { reg, .. } => {
                let next = reg.checked_add(1).and_then(|next| inst.read(Reg::V(next)));
                Some([
                    self.read_vector(inst.read(Reg::V(reg))),
                    self.read_vector(next),
                ])
            }
            Operand::Scalar { code, .. } if code != NULL => {
                let next = code.checked_add(1).and_then(|next| inst.read(Reg::S(next)));
                let low = self.read_scalar(inst.read(Reg::S(code)));
                Some([Lanes::Same(low), Lanes::Same(self.read_scalar(next))])
            }
            _ => None,
        }
    }

    fn step_lanes(&mut self, inst: &Inst, v: &Valu, name: &str, modified: bool) {
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            for &(_, w) in &inst.writes {
                self.recorded.insert(w, Recorded::Scalar(Symbol::Unknown));
            }
            return;
        };
        let Some(w) = inst.write(Reg::V(reg)) else {
            return;
        };
        let old = self.read_vector(inst.read(Reg::V(reg)));
        let mut written = self.exec;
        let first = match (v.dpp, v.src.first()) {
            (Some(dpp), Some(src)) => {
                if self.exec != self.all {
                    self.record_unknown_lanes(w);
                    return;
                }
                self.move_first(inst, src, dpp, &mut written)
            }
            (None, Some(src)) => Some(self.spread(self.read_operand(inst, src))),
            (_, None) => None,
        };
        let mut lanes = match first {
            Some(first) if !modified => self.compute_lanes(inst, v, name, &first),
            _ => [Symbol::Unknown; MOST_LANES],
        };
        for lane in 0..self.width {
            if (written >> lane) & 1 == 0 {
                lanes[lane] = self.lane_of(old, lane);
            }
        }
        self.record_lanes(w, &lanes);
    }

    fn move_first(
        &self,
        inst: &Inst,
        src: &Operand,
        dpp: Dpp,
        written: &mut u64,
    ) -> Option<LaneSymbols> {
        let route = Route::decode(dpp)?;
        let from = self.read_operand(inst, src);
        let mut moved = [Symbol::Unknown; MOST_LANES];
        for lane in 0..self.width {
            match route.fetch(lane) {
                Fetch::Lane(source) => moved[lane] = self.lane_of(from, source),
                Fetch::Zero => moved[lane] = Symbol::Const(0),
                Fetch::Skip => *written &= !(1 << lane),
            }
        }
        Some(moved)
    }

    fn compute_lanes(&self, inst: &Inst, v: &Valu, name: &str, first: &LaneSymbols) -> LaneSymbols {
        let mut out = [Symbol::Unknown; MOST_LANES];
        let second = v.src.get(1).map(|o| self.read_operand(inst, o));
        let lanes = 0..self.width;
        match (name, second) {
            ("v_mov_b32", _) => out = *first,
            ("v_bfrev_b32", _) => {
                for lane in lanes {
                    if let Symbol::Const(k) = first[lane] {
                        out[lane] = Symbol::Const(k.reverse_bits());
                    }
                }
            }
            ("v_cndmask_b32", Some(second)) => {
                let mask = match v.src.get(2) {
                    Some(&Operand::Scalar { code, .. }) => inst.read(Reg::S(code)),
                    _ => None,
                };
                let Some(mask) = mask.filter(|mask| self.derived_masks.contains(mask)) else {
                    return out;
                };
                for lane in lanes {
                    if let (Symbol::Const(ident), Symbol::Own(src)) =
                        (first[lane], self.lane_of(second, lane))
                    {
                        out[lane] = Symbol::masked_input(src, mask, ident, lane);
                    }
                }
            }
            ("v_permlanex16_b32", _) => {
                let selectors = (read_number(v.src.get(1)), read_number(v.src.get(2)));
                let (Some(low), Some(high)) = selectors else {
                    return out;
                };
                let select = u64::from(low) | (u64::from(high) << 32);
                for lane in lanes {
                    out[lane] = first[route::exchange(select, lane)];
                }
            }
            ("v_sub_nc_u32", Some(second)) => {
                for lane in lanes {
                    out[lane] = symbol::subtract(first[lane], self.lane_of(second, lane));
                }
            }
            (_, Some(second)) => {
                let Some(op) = Op::from_mnemonic(name) else {
                    return out;
                };
                for lane in lanes {
                    out[lane] = symbol::combine(op, first[lane], self.lane_of(second, lane));
                }
            }
            (_, None) => {}
        }
        out
    }

    fn read_operand(&self, inst: &Inst, o: &Operand) -> Lanes {
        match *o {
            Operand::Vector { reg, .. } => self.read_vector(inst.read(Reg::V(reg))),
            _ => Lanes::Same(self.read_uniform_operand(inst, o)),
        }
    }

    fn read_uniform_operand(&self, inst: &Inst, o: &Operand) -> Symbol {
        match *o {
            Operand::Scalar { code, .. } if code != NULL => {
                self.read_scalar(inst.read(Reg::S(code)))
            }
            Operand::Const(code) => inline(code).map_or(Symbol::Unknown, Symbol::Const),
            Operand::Literal(x) => Symbol::Const(x),
            _ => Symbol::Unknown,
        }
    }

    fn read_vector(&self, x: Option<Value>) -> Lanes {
        let Some(x) = x else {
            return Lanes::Same(Symbol::Unknown);
        };
        match self.recorded.get(&x) {
            Some(&Recorded::Vector(lanes)) => lanes,
            _ => Lanes::Same(Symbol::Own(x)),
        }
    }

    fn read_scalar(&self, x: Option<Value>) -> Symbol {
        let Some(x) = x else {
            return Symbol::Unknown;
        };
        match self.recorded.get(&x) {
            Some(&Recorded::Scalar(s)) => s,
            _ => Symbol::Uniform(x),
        }
    }

    fn lane_of(&self, lanes: Lanes, lane: usize) -> Symbol {
        match lanes {
            Lanes::Same(s) => s,
            Lanes::Stored(start) => self.stored[start + lane],
        }
    }

    fn spread(&self, lanes: Lanes) -> LaneSymbols {
        let mut out = [Symbol::Unknown; MOST_LANES];
        for lane in 0..self.width {
            out[lane] = self.lane_of(lanes, lane);
        }
        out
    }

    fn record_lanes(&mut self, w: Value, lanes: &LaneSymbols) {
        let lanes = &lanes[..self.width];
        let kept = if lanes.iter().all(|s| *s == lanes[0]) {
            Lanes::Same(lanes[0])
        } else {
            self.stored.extend_from_slice(lanes);
            Lanes::Stored(self.stored.len() - lanes.len())
        };
        self.recorded.insert(w, Recorded::Vector(kept));
    }

    fn record_unknown_lanes(&mut self, w: Value) {
        let unknown = Recorded::Vector(Lanes::Same(Symbol::Unknown));
        self.recorded.insert(w, unknown);
    }

    fn collect_shapes(&self) -> HashMap<Value, Shape> {
        let shape = |recorded: Recorded| match recorded {
            Recorded::Scalar(s) | Recorded::Vector(Lanes::Same(s)) => {
                symbol::shape_uniform(s, self.all)
            }
            Recorded::Vector(Lanes::Stored(start)) => {
                symbol::shape_lanes(&self.stored[start..start + self.width])
            }
        };
        self.recorded
            .iter()
            .filter_map(|(&w, &recorded)| Some((w, shape(recorded)?)))
            .collect()
    }
}

fn read_exec_constant(inst: &Inst, name: &str) -> Option<u64> {
    if !name.starts_with("s_mov_b") {
        return None;
    }
    let Fields::Sop { src, .. } = &inst.fields else {
        return None;
    };
    let wide = name == "s_mov_b64";
    match *src.first()? {
        Operand::Scalar { code: NULL, .. } => Some(0),
        Operand::Const(code @ 128..=208) => {
            let k = inline(code)?;
            Some(if wide {
                i64::from(k as i32) as u64
            } else {
                u64::from(k)
            })
        }
        Operand::Const(code) if !wide => inline(code).map(u64::from),
        Operand::Literal(x) => Some(u64::from(x)),
        _ => None,
    }
}

fn read_number(o: Option<&Operand>) -> Option<u32> {
    match *o? {
        Operand::Const(code) => inline(code),
        Operand::Literal(x) => Some(x),
        _ => None,
    }
}
