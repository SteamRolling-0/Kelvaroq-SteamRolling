// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::gfx10::{Fields, Operand};
use crate::ir::{EXEC, Inst, Reg, Value};
use crate::structure::{Bool, LaneExit};

use super::Waterfall;
use super::graph::{Term, plain};
use super::tracer::Tracer;

const NO_LOOP: &str = "a descriptor read from the first lane outside a waterfall loop";
const SPLIT: &str = "a waterfall loop nested in another or split over blocks";
const NOT_SELECTED: &str = "a waterfall loop whose compares do not select the access's lanes";
const BAD_RETRY: &str = "a waterfall loop whose retry does not keep the lanes still waiting";

const COMPARE_STEPS: usize = 16;

fn equality_dwords(name: &str) -> Option<u8> {
    let ty = name
        .strip_prefix("v_cmp_eq_")
        .or_else(|| name.strip_prefix("v_cmpx_eq_"))?;
    match ty {
        "u32" | "i32" => Some(1),
        "u64" | "i64" => Some(2),
        _ => None,
    }
}

impl Tracer<'_> {
    pub(super) fn prove(
        &mut self,
        b: usize,
        accesses: &[usize],
        reads: &[Value],
    ) -> Result<Waterfall, &'static str> {
        let g = self.g;
        let Some(lanes) = self.lanes else {
            return Err(NO_LOOP);
        };
        let block = &g.p.blocks[b];
        let (Some(last), Some(&access)) = (block.insts.last(), accesses.first()) else {
            return Err(NO_LOOP);
        };
        let LaneExit::Branch {
            taken, not_taken, ..
        } = lanes.exits[b]
        else {
            return Err(NO_LOOP);
        };
        if taken != b || not_taken == b || last.name() != "s_cbranch_execnz" {
            return Err(NO_LOOP);
        }
        if reads.iter().any(|&r| g.block_of(r) != Some(b)) {
            return Err(SPLIT);
        }
        let chosen = self.exec_bits(&block.insts[access]).ok_or(NOT_SELECTED)?;
        if accesses
            .iter()
            .any(|&i| self.exec_bits(&block.insts[i]) != Some(chosen))
        {
            return Err(NOT_SELECTED);
        }
        let retry = self.exec_bits(last).ok_or(BAD_RETRY)?;
        let earliest = reads.first().and_then(|&r| g.writer(r)).ok_or(NO_LOOP)?;
        let waiting = self.exec_bits(earliest.inst).ok_or(NOT_SELECTED)?;
        for &r in reads {
            let ready = g
                .writer(r)
                .is_some_and(|w| w.site.1 < access && self.exec_bits(w.inst) == Some(waiting));
            if !ready {
                return Err(NOT_SELECTED);
            }
        }

        let reached = (lanes.reach[b], true);
        let mut required = vec![(waiting, true)];
        let mut proof = Waterfall::default();
        for (i, inst) in block.insts[..access].iter().enumerate() {
            let Some(dwords) = equality_dwords(inst.name()) else {
                continue;
            };
            let Fields::Valu(f) = &inst.fields else {
                continue;
            };
            if !plain(f) {
                continue;
            }
            let Some(compared) = self.compared_broadcasts(inst, i, b, dwords, reads) else {
                continue;
            };
            let target = if inst.name().starts_with("v_cmpx_") {
                EXEC
            } else {
                match f.dst {
                    Some(Operand::Scalar { code, .. }) => code,
                    _ => continue,
                }
            };
            let Some(matched) = self.written_bits(inst, target) else {
                continue;
            };
            if self.meet(&[reached, (chosen, true), (matched, false)]) {
                continue;
            }
            required.push((matched, true));
            proof.compares.push((b, i));
            for v in compared {
                if !proof.reads.contains(&v) {
                    proof.reads.push(v);
                }
            }
        }
        if reads.iter().any(|r| !proof.reads.contains(r))
            || self.meet(&[reached, (chosen, true), (waiting, false)])
        {
            return Err(NOT_SELECTED);
        }
        let mut unmatched = required;
        unmatched.extend([reached, (chosen, false)]);
        if self.meet(&unmatched) {
            return Err(NOT_SELECTED);
        }
        if self.meet(&[reached, (retry, true), (waiting, false)])
            || self.meet(&[reached, (retry, true), (chosen, true)])
            || self.meet(&[reached, (waiting, true), (chosen, false), (retry, false)])
        {
            return Err(BAD_RETRY);
        }
        Ok(proof)
    }

    fn compared_broadcasts(
        &self,
        inst: &Inst,
        i: usize,
        b: usize,
        dwords: u8,
        reads: &[Value],
    ) -> Option<Vec<Value>> {
        let g = self.g;
        let Fields::Valu(f) = &inst.fields else {
            return None;
        };
        let (first, second) = (f.src.first()?, f.src.get(1)?);
        'pairs: for (scalar, vector) in [(first, second), (second, first)] {
            let (&Operand::Scalar { code, .. }, &Operand::Vector { reg, .. }) = (scalar, vector)
            else {
                continue;
            };
            let mut found = Vec::with_capacity(usize::from(dwords));
            for k in 0..dwords {
                let broadcast = code
                    .checked_add(k)
                    .and_then(|c| inst.read(Reg::S(c)))
                    .map(|v| g.origin(v));
                let Some(Term::Val(r)) = broadcast else {
                    continue 'pairs;
                };
                let made_before = g.writer(r).is_some_and(|w| w.site.0 == b && w.site.1 < i);
                if reads.binary_search(&r).is_err() || !made_before {
                    continue 'pairs;
                }
                let held = reg.checked_add(k).and_then(|x| inst.read(Reg::V(x)));
                let (Some(source), Some(held)) = (g.first_lane(r, false), held) else {
                    continue 'pairs;
                };
                if g.settled_lane(source, COMPARE_STEPS) != g.settled_lane(held, COMPARE_STEPS) {
                    continue 'pairs;
                }
                found.push(r);
            }
            return Some(found);
        }
        None
    }

    fn exec_bits(&self, inst: &Inst) -> Option<Bool> {
        let lanes = self.lanes?;
        let low = inst.read(Reg::S(EXEC))?;
        let high = if self.g.p.wave64 {
            Some(inst.read(Reg::S(EXEC + 1))?)
        } else {
            None
        };
        lanes.mask_bits(low, high)
    }

    fn written_bits(&self, inst: &Inst, code: u8) -> Option<Bool> {
        let lanes = self.lanes?;
        let low = inst.write(Reg::S(code))?;
        let high = if self.g.p.wave64 {
            Some(inst.write(Reg::S(code.checked_add(1)?))?)
        } else {
            None
        };
        lanes.mask_bits(low, high)
    }
}
