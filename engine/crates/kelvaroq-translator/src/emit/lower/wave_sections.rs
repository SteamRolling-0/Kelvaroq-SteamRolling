// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod locality;

use std::collections::HashMap;
use std::ops::Range;

use super::{Lower, MaskData, Val, Why, need};
use crate::emit::bitcode::{Attr, Bin, Ty, V, pred};
use crate::emit::shader::flags;
use crate::emit::wave::{Op, Shape, sections};
use crate::ir::{Program, Value};
use crate::structure::Structured;
use locality::{Classes, SOME_PATHS_ONLY, Survey};

const STEP_NOT_FOLLOWED: Why = "a whole-wave section step the simulation does not follow";
const PREFIX_NOT_SUM: Why = "a wave prefix of an operation other than a sum";
const MOST_PASSES: usize = 16;

pub(in crate::emit) fn wave_local(
    p: &Program,
    st: &Structured,
) -> Result<(), (usize, &'static str)> {
    let survey = Survey::new(p, st);
    let mut classes = Classes::default();
    for _ in 0..MOST_PASSES {
        let before = classes.clone();
        survey.sweep(&mut classes, false)?;
        if classes.same_as(&before) {
            return survey.sweep(&mut classes, true);
        }
    }
    Err((0, SOME_PATHS_ONLY))
}

#[derive(Clone, Copy)]
struct WaveOp {
    op: Op,
    src: Value,
    mask: Value,
    ident: u32,
    scan: Option<bool>,
}

impl Lower<'_> {
    pub(super) fn find_sections(&mut self) {
        let p = self.x.p;
        let mut stepped: HashMap<Value, (usize, Range<usize>)> = HashMap::new();
        for b in 0..p.blocks.len() {
            let found = sections(p, b);
            for (&open, section) in &found {
                let steps = open + 1..section.end;
                let written = p.blocks[b].insts[steps.clone()]
                    .iter()
                    .flat_map(|step| &step.writes);
                stepped.extend(written.map(|&(_, v)| (v, (b, steps.clone()))));
            }
            if !found.is_empty() {
                self.sections.insert(b, found);
            }
        }
        if stepped.is_empty() {
            return;
        }
        let outside = |v: &Value, b: usize, at: Option<usize>| match stepped.get(v) {
            Some((home, steps)) => !at.is_some_and(|i| *home == b && steps.contains(&i)),
            None => false,
        };
        let outgoing = &mut self.stage_state.outgoing;
        for (b, block) in p.blocks.iter().enumerate() {
            for v in block.phis.iter().flat_map(|phi| &phi.args) {
                if outside(v, b, None) {
                    outgoing.insert(*v);
                }
            }
            for (i, inst) in block.insts.iter().enumerate() {
                for (_, v) in &inst.reads {
                    if outside(v, b, Some(i)) {
                        outgoing.insert(*v);
                    }
                }
            }
        }
    }

    pub(super) fn section_step(&mut self, b: usize, open: usize, j: usize) {
        let p = self.x.p;
        for &(_, v) in &p.blocks[b].insts[j].writes {
            let shape = if self.stage_state.outgoing.contains(&v) {
                self.sections[&b][&open].shapes.get(&v).copied()
            } else {
                None
            };
            let val = match shape {
                None => Val::Missing(STEP_NOT_FOLLOWED),
                Some(shape) => {
                    let own_or = self.own_bits.totals.contains(&v);
                    match self.make_section_value(shape, own_or) {
                        Ok(x) => Val::I32(x),
                        Err(why) => Val::Missing(why),
                    }
                }
            };
            self.vals.insert(v, val);
        }
    }

    fn make_section_value(&mut self, shape: Shape, own_or: bool) -> Result<V, Why> {
        match shape {
            Shape::K(k) => Ok(self.s.m.i32(k)),
            Shape::Value(v) => self.i32_of(v),
            Shape::Masked(src, mask, ident) => self.section_term(src, mask, ident),
            Shape::Active(op, src, mask, ident) => {
                let w = WaveOp {
                    op,
                    src,
                    mask,
                    ident,
                    scan: None,
                };
                self.section_wave_op(w, own_or)
            }
            Shape::Prefix(op, src, mask, ident, inclusive) => {
                let w = WaveOp {
                    op,
                    src,
                    mask,
                    ident,
                    scan: Some(inclusive),
                };
                self.section_wave_op(w, own_or)
            }
            Shape::ActiveF64(lo, hi, mask, high) => self.active_f64_sum(lo, hi, mask, high),
        }
    }

    fn section_term(&mut self, src: Value, mask: Value, ident: u32) -> Result<V, Why> {
        let &lanes = self
            .x
            .st
            .masks
            .get(&mask)
            .ok_or("a wave reduction's untracked mask")?;
        let c = self.cur;
        let on = self.boolean(lanes, c)?;
        let x = self.i32_of(src)?;
        let other = self.s.m.i32(ident);
        let c = self.cur;
        Ok(self.s.m.select(c, on, x, other))
    }

    fn section_wave_op(&mut self, w: WaveOp, own_or: bool) -> Result<V, Why> {
        let min_or_max = matches!(
            w.op,
            Op::MinU | Op::MaxU | Op::MinI | Op::MaxI | Op::MinF | Op::MaxF
        );
        if self.mask_data == MaskData::None && (w.scan.is_some() || !min_or_max) {
            return Err("a wave reduction in a mesh shader");
        }
        let term = self.section_term(w.src, w.mask, w.ident)?;
        self.s.flags |= flags::WAVE_OPS;
        if w.op == Op::AddH {
            return match w.scan {
                Some(_) => Err(PREFIX_NOT_SUM),
                None => self.half_sum(term),
            };
        }
        let float = is_float(w.op);
        let operand = if float { self.as_float(term) } else { term };
        let (ty, suffix) = self.wave_lane_type(float);
        let c = self.cur;
        let result = match (w.scan, bit_operation(w.op)) {
            (Some(inclusive), _) => {
                if !matches!(w.op, Op::AddU | Op::AddF) {
                    return Err(PREFIX_NOT_SUM);
                }
                let (sum, sign) = (self.s.m.i8(0), self.s.m.i8(1));
                let below = self.s.op(
                    c,
                    &format!("wavePrefixOp{suffix}"),
                    Attr::NoUnwind,
                    ty,
                    121,
                    &[operand, sum, sign],
                );
                if inclusive {
                    self.s.m.bin(c, Bin::Add, below, operand)
                } else {
                    below
                }
            }
            (None, Some(bit)) => {
                let bit = self.s.m.i8(bit);
                self.s.op(
                    c,
                    &format!("waveActiveBit{suffix}"),
                    Attr::NoUnwind,
                    ty,
                    120,
                    &[operand, bit],
                )
            }
            (None, None) => {
                let (kind, sign) = active_operation(w.op);
                let (kind, sign) = (self.s.m.i8(kind), self.s.m.i8(sign));
                self.s.op(
                    c,
                    &format!("waveActiveOp{suffix}"),
                    Attr::NoUnwind,
                    ty,
                    119,
                    &[operand, kind, sign],
                )
            }
        };
        let result = self.join_wave_halves(w, result, operand, own_or)?;
        Ok(if float { self.as_int(result) } else { result })
    }

    fn join_wave_halves(
        &mut self,
        w: WaveOp,
        result: V,
        operand: V,
        own_or: bool,
    ) -> Result<V, Why> {
        let Some(small) = self.exchange.as_ref().map(|&(_, small, _)| small) else {
            return Ok(result);
        };
        if self.local || small {
            return Ok(result);
        }
        let b = self.cur_ir;
        if own_or && w.scan.is_none() && w.op == Op::Or && !self.all_lanes(b) {
            return Ok(result);
        }
        if !self.all_lanes(b) {
            need(b);
            return Err("a wave reduction where not every lane runs");
        }
        let float = is_float(w.op);
        let (ty, suffix) = self.wave_lane_type(float);
        if w.scan.is_some() {
            let sign = u8::from(w.op == Op::AddU);
            let (sum, sign) = (self.s.m.i8(0), self.s.m.i8(sign));
            let c = self.cur;
            let total = self.s.op(
                c,
                &format!("waveActiveOp{suffix}"),
                Attr::NoUnwind,
                ty,
                119,
                &[operand, sum, sign],
            );
            let total = if float { self.as_int(total) } else { total };
            let (lower, _) = self.exchange_halves(self.cur, total);
            let lower = if float { self.as_float(lower) } else { lower };
            let lane = self.console_lane();
            let half = self.s.m.i32(32);
            let c = self.cur;
            let upper = self.s.m.cmp(c, pred::IUGE, lane, half);
            let zero = if float {
                self.s.m.f32(0)
            } else {
                self.s.m.i32(0)
            };
            let carried = self.s.m.select(c, upper, lower, zero);
            return Ok(self.s.m.bin(c, Bin::Add, result, carried));
        }
        let mine = if float { self.as_int(result) } else { result };
        let (lower, mut upper) = self.exchange_halves(self.cur, mine);
        if let Some(has_upper) = self.has_upper() {
            let ident = self.s.m.i32(w.ident);
            let c = self.cur;
            upper = self.s.m.select(c, has_upper, upper, ident);
        }
        let (lower, upper) = if float {
            (self.as_float(lower), self.as_float(upper))
        } else {
            (lower, upper)
        };
        let c = self.cur;
        let joined = match w.op {
            Op::AddU | Op::AddF => self.s.m.bin(c, Bin::Add, lower, upper),
            Op::Or => self.s.m.bin(c, Bin::Or, lower, upper),
            Op::And => self.s.m.bin(c, Bin::And, lower, upper),
            Op::Xor => self.s.m.bin(c, Bin::Xor, lower, upper),
            Op::MinU | Op::MaxU | Op::MinI | Op::MaxI | Op::MinF | Op::MaxF => {
                let opcode = binary_opcode(w.op);
                self.s.op(
                    c,
                    &format!("binary{suffix}"),
                    Attr::ReadNone,
                    ty,
                    opcode,
                    &[lower, upper],
                )
            }
            Op::AddH => unreachable!("a sum of halves is made apart"),
        };
        Ok(joined)
    }

    fn wave_lane_type(&self, float: bool) -> (Ty, &'static str) {
        if float {
            (self.s.t.f32, ".f32")
        } else {
            (self.s.t.i32, ".i32")
        }
    }
}

fn is_float(op: Op) -> bool {
    matches!(op, Op::AddF | Op::MinF | Op::MaxF)
}

fn bit_operation(op: Op) -> Option<u8> {
    match op {
        Op::And => Some(0),
        Op::Or => Some(1),
        Op::Xor => Some(2),
        _ => None,
    }
}

fn active_operation(op: Op) -> (u8, u8) {
    let kind = match op {
        Op::MinU | Op::MinI | Op::MinF => 2,
        Op::MaxU | Op::MaxI | Op::MaxF => 3,
        _ => 0,
    };
    let unsigned = matches!(op, Op::AddU | Op::MinU | Op::MaxU);
    (kind, u8::from(unsigned))
}

fn binary_opcode(op: Op) -> u32 {
    let first_max = if is_float(op) {
        35
    } else if matches!(op, Op::MinI | Op::MaxI) {
        37
    } else {
        39
    };
    first_max + u32::from(matches!(op, Op::MinU | Op::MinI | Op::MinF))
}
