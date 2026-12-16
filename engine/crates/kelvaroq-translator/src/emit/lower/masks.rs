// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    LANE_MASK, Lower, MASK_ELSEWHERE, Val, Why, mask_bits_off, mask_root_off, need, zero_mask_on,
};
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::emit::fired;
use crate::emit::shader::flags;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{EXEC, Inst, Reg, Value};
use crate::structure::{Atom, Bool, Structured};

pub(in crate::emit) fn reads_mask_as_data(st: &Structured, i: &Inst) -> bool {
    let is_mask = |w: Value| st.masks.contains_key(&w) || st.highs.contains_key(&w);
    let sources = match &i.fields {
        Fields::Sop { src, .. } => {
            if i.writes
                .iter()
                .any(|&(reg, w)| matches!(reg, Reg::S(_)) && is_mask(w))
            {
                return false;
            }
            src
        }
        Fields::Valu(v) if i.name() != "v_cndmask_b32" && !i.name().contains("_co_ci_") => &v.src,
        _ => return false,
    };
    sources.iter().any(|op| match *op {
        Operand::Scalar { code, .. } => code != NULL && i.read(Reg::S(code)).is_some_and(is_mask),
        _ => false,
    })
}

impl Lower<'_> {
    pub(super) fn is_low_mask(&self, v: Option<Value>) -> bool {
        let Some(dword) = v else { return false };
        self.x.st.masks.contains_key(&dword)
    }

    pub(super) fn mask_dword(&mut self, v: Value) -> Result<V, Why> {
        let st = self.x.st;
        let (mut low, high) = match st.highs.get(&v) {
            Some(&low) => (low, true),
            None => (v, false),
        };
        let exchanging = matches!(self.exchange, Some((_, false, _)));
        if !self.local
            && !mask_root_off()
            && exchanging
            && let Some(&b) = self.def_block.get(&low)
            && !self.all_lanes(b)
            && let Some(source) = self.entry_mask_copied_by(b, low)
        {
            fired("ALU-13");
            low = source;
        }
        if !st.active.contains(&low) && !mask_root_off() {
            let root = self.mask_origin(low, &mut Vec::new());
            if root != low
                && st.active.contains(&root)
                && st.masks.contains_key(&root)
                && (!high || st.highs.get(&self.mask_origin(v, &mut Vec::new())) == Some(&root))
            {
                fired("ALU-13");
                low = root;
            }
        }
        if !st.active.contains(&low) && !mask_bits_off() {
            let made = if mask_root_off() {
                v
            } else {
                self.mask_origin(v, &mut Vec::new())
            };
            if let Ok(Some(x)) = self.mask_bitwise(made) {
                fired("ALU-13");
                return Ok(x);
            }
        }
        let &lanes = st.masks.get(&low).ok_or(LANE_MASK)?;
        if lanes == Bool::FALSE && zero_mask_on() {
            if self.exchange.is_some() || !st.active.contains(&low) {
                fired("ALU-13");
            }
            return Ok(self.s.m.i32(0));
        }
        let written = self.def_block.get(&low).copied();
        let whole =
            self.exchange.is_some() && !self.local && written.is_none_or(|b| self.all_lanes(b));
        if !st.active.contains(&low) && !whole {
            if self.exchange.is_some() && !self.local {
                need(written.unwrap_or(0));
            }
            return Err(MASK_ELSEWHERE);
        }
        let (lo, hi) = match self.ballots.get(&low) {
            Some(&pair) => pair,
            None => self.ballot(low, lanes, written)?,
        };
        Ok(if high { hi } else { lo })
    }

    fn ballot(&mut self, low: Value, lanes: Bool, written: Option<usize>) -> Result<(V, V), Why> {
        let at = match written {
            None => self.s.entry,
            Some(b) if b == self.cur_ir => self.cur,
            Some(b) => self.tail[b].ok_or("a lane mask written after its use")?,
        };
        if !self.balloting.insert(low) {
            return Err("a lane mask whose lanes depend on its own value");
        }
        let bit = self.boolean(lanes, at);
        self.balloting.remove(&low);
        let bit = bit?;
        let i32t = self.s.t.i32;
        let four = self.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let votes = self
            .s
            .op(at, "waveActiveBallot", Attr::NoUnwind, four, 116, &[bit]);
        self.s.flags |= flags::WAVE_OPS;
        let mut lo = self.s.m.extract(at, votes, 0);
        let mut hi = self.s.m.extract(at, votes, 1);
        if self.exchange.is_some() {
            if self.local {
                if !self.mask_consumer && !self.local_any {
                    return Err("a lane mask read as data in a half-wave");
                }
            } else if matches!(self.exchange, Some((_, false, _)))
                && let Some(b) = written
                && !self.all_lanes(b)
            {
                need(b);
                return Err("a lane mask exchanged where not every lane runs");
            }
            (lo, hi) = self.exchange_halves(at, lo);
        }
        self.ballots.insert(low, (lo, hi));
        Ok((lo, hi))
    }

    pub(super) fn boolean(&mut self, b: Bool, at: usize) -> Result<V, Why> {
        let (node, reordered) = match self.reordered.import(&self.x.st.bools, b) {
            Some(imported) => (imported, true),
            None => (b, false),
        };
        self.lowered(node, reordered, at)
    }

    pub(super) fn atom(&mut self, atom: Atom, at: usize) -> Result<V, Why> {
        match atom {
            Atom::Lane(v) => match self.lane_bits.get(&v) {
                Some(&bit) => Ok(bit),
                None => Err(self
                    .lane_bit_failures
                    .get(&v)
                    .copied()
                    .unwrap_or("a lane mask from a carry")),
            },
            Atom::Uniform(v) => match self.get(v)? {
                Val::Bit(x) => Ok(x),
                Val::I32(x) => {
                    let zero = self.s.m.i32(0);
                    Ok(self.s.m.cmp(at, pred::NE, x, zero))
                }
                Val::Missing(why) => Err(why),
            },
            Atom::Phi(id) => {
                if let Some(&join) = self.mask_joins.get(&id) {
                    return Ok(join);
                }
                let &(b, i) = self
                    .phi_at
                    .get(&id)
                    .ok_or("a lane-mask join without a phi")?;
                let start = self.block[b].ok_or("an unreachable join")?;
                let i1 = self.s.t.i1;
                let join = self.s.m.phi(start, i1);
                self.pending_masks.push((join, b, i));
                self.mask_joins.insert(id, join);
                Ok(join)
            }
            Atom::Quad(_) => Ok(self.s.m.bool(true)),
            Atom::QuadLive(v) => self.quad_live(v),
            Atom::Opaque(lo, hi) if self.console_lanes => {
                let words: &[Value] = if self.x.native.wave64 {
                    &[lo, hi]
                } else {
                    &[lo]
                };
                let mut numbers = Vec::with_capacity(words.len());
                for &word in words {
                    let Val::I32(x) = self.get(word)? else {
                        return Err("an opaque lane mask");
                    };
                    numbers.push(x);
                }
                Ok(self.numeric_mask_bit(at, numbers[0], numbers.get(1).copied()))
            }
            Atom::Constant(k) if self.console_lanes => {
                let [lo, hi] = [k as u32, (k >> 32) as u32].map(|half| self.s.m.i32(half));
                Ok(self.numeric_mask_bit(at, lo, Some(hi)))
            }
            Atom::Opaque(..) => Err("an opaque lane mask"),
            Atom::Constant(_) => Err("a constant lane mask"),
        }
    }

    pub(super) fn numeric_mask_bit(&mut self, at: usize, lo: V, hi: Option<V>) -> V {
        self.s.flags |= flags::WAVE_OPS;
        let lane = self.lane_number(at);
        let [low_bits, half, one, zero] = [31, 32, 1, 0].map(|k| self.s.m.i32(k));
        let word = hi.map_or(lo, |hi| {
            let lower = self.s.m.cmp(at, pred::IULT, lane, half);
            self.s.m.select(at, lower, lo, hi)
        });
        let within = self.s.m.bin(at, Bin::And, lane, low_bits);
        let down = self.s.m.bin(at, Bin::LShr, word, within);
        let own = self.s.m.bin(at, Bin::And, down, one);
        self.s.m.cmp(at, pred::NE, own, zero)
    }

    fn lane_number(&mut self, at: usize) -> V {
        if self.exchange.is_some() {
            return self.console_lane();
        }
        if self.halves.is_none() {
            let i32t = self.s.t.i32;
            return self
                .s
                .op(at, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        }
        let thread = self.console_thread();
        let in_wave = self.s.m.i32(63);
        let entry = self.s.entry;
        self.s.m.bin(entry, Bin::And, thread, in_wave)
    }

    pub(super) fn record_lane_bit(&mut self, inst: &Inst, bit: V) {
        let Fields::Valu(v) = &inst.fields else {
            return;
        };
        let low = match (inst.name().starts_with("v_cmpx"), v.dst) {
            (true, _) => inst.write(Reg::S(EXEC)),
            (false, Some(Operand::Scalar { code, .. })) => inst.write(Reg::S(code)),
            (false, _) => None,
        };
        if let Some(low) = low {
            self.lane_bits.insert(low, bit);
        }
        let formless: Vec<Value> = inst
            .writes
            .iter()
            .map(|&(_, w)| w)
            .filter(|w| !self.vals.contains_key(w))
            .collect();
        for w in formless {
            self.vals.insert(w, Val::Missing(LANE_MASK));
        }
    }

    pub(super) fn constant_compare(&mut self, inst: &Inst, answer: Option<bool>) {
        let shared = self.s.m.bool(matches!(answer, Some(true)));
        self.record_lane_bit(inst, shared);
    }
}
