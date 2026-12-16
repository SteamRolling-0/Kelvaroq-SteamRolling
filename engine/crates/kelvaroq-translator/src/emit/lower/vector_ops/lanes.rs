// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{FIRST_OWN, FIRST_REFUSED, HAZARDS, Lower, MaskData, Why, firstlane_own, need};
use super::dx;
use crate::emit::bitcode::{Attr, Bin, Cast, V, pred};
use crate::emit::fired;
use crate::emit::shader::flags;
use crate::gfx10::{Operand, Valu};
use crate::ir::{Inst, Reg};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Permute {
    Row,
    OtherRow,
}

impl Lower<'_> {
    pub(super) fn lower_lane_permute(
        &mut self,
        inst: &Inst,
        permute: Permute,
        guard: Option<V>,
    ) -> Result<(), Why> {
        self.allow_cross_lane(false)?;
        let x = self.src(inst, 0)?;
        let low_word = self.src(inst, 1)?;
        let high_word = self.src(inst, 2)?;
        let (c, i32t) = (self.cur, self.s.t.i32);
        let lane = self.s.op(
            c,
            "waveGetLaneIndex",
            Attr::ReadOnly,
            i32t,
            dx::WAVE_GET_LANE_INDEX,
            &[],
        );
        let [in_row, eight, seven, two, sixteen, half_start, row_start] =
            [15, 8, 7, 2, 16, 0xFFFF_FFE0, 0xFFFF_FFF0].map(|k| self.s.m.i32(k));
        let place = self.s.m.bin(c, Bin::And, lane, in_row);
        let upper = self.s.m.cmp(c, pred::IUGE, place, eight);
        let word = self.s.m.select(c, upper, high_word, low_word);
        let nibble = self.s.m.bin(c, Bin::And, place, seven);
        let shift = self.s.m.bin(c, Bin::Shl, nibble, two);
        let picked = self.s.m.bin(c, Bin::LShr, word, shift);
        let picked = self.s.m.bin(c, Bin::And, picked, in_row);
        let row = match permute {
            Permute::OtherRow => {
                let half = self.s.m.bin(c, Bin::And, lane, half_start);
                let own = self.s.m.bin(c, Bin::And, lane, sixteen);
                let other = self.s.m.bin(c, Bin::Xor, own, sixteen);
                self.s.m.bin(c, Bin::Or, half, other)
            }
            Permute::Row => self.s.m.bin(c, Bin::And, lane, row_start),
        };
        let from = self.s.m.bin(c, Bin::Or, row, picked);
        let r = self.read_lane(x, from);
        self.write_int(inst, r, guard)
    }

    pub(super) fn lower_lane_read(&mut self, inst: &Inst, guard: Option<V>) -> Result<(), Why> {
        let a = self.src(inst, 0)?;
        let selector = self.src(inst, 1)?;
        let lane = if self.mask_data == MaskData::Host && !matches!(selector, V::Const(_)) {
            self.s.flags |= flags::WAVE_OPS;
            selector
        } else {
            self.allow_cross_lane(false)?;
            self.lane_selector(selector)
        };
        let Some((slot, small)) = self.exchange.as_ref().map(|e| (e.0, e.1)) else {
            let r = self.read_lane(a, lane);
            return self.write_int(inst, r, guard);
        };
        let r = if self.local {
            if !self.local_any {
                return Err("a lane read in a half-wave");
            }
            let in_half = self.s.m.i32(31);
            let c = self.cur;
            let own = self.s.m.bin(c, Bin::And, lane, in_half);
            self.read_lane(a, own)
        } else if small {
            self.read_lane(a, lane)
        } else if !self.all_lanes(self.cur_ir) {
            need(self.cur_ir);
            return Err("a lane read where not every lane runs");
        } else if self.batch_slots.is_some() {
            self.lane_reads(inst, a, selector, lane)
        } else {
            self.lane_through_exchange(a, lane, slot)
        };
        self.write_int(inst, r, guard)
    }

    fn lane_through_exchange(&mut self, a: V, lane: V, slot: u32) -> V {
        let console = self.console_lane();
        let c = self.cur;
        let holder = self.s.m.cmp(c, pred::EQ, console, lane);
        let pair = self.exchange_pair(slot);
        let opened = self.begin_guarded(Some(holder));
        let lds = self.s.lds();
        let dword = |l: &mut Self, at: usize| l.s.m.element(at, lds, pair);
        let inside = self.cur;
        let place = dword(self, inside);
        self.s.m.store(inside, place, a);
        self.end_guarded(opened, &[]);
        let join = self.cur;
        self.group_sync(join);
        let place = dword(self, join);
        let loaded = self.s.m.load(join, place);
        self.group_sync(join);
        let Some(there) = self.lane_in_group(join, lane) else {
            return loaded;
        };
        let zero = self.s.m.i32(0);
        self.s.m.select(join, there, loaded, zero)
    }

    pub(super) fn lower_lane_write(
        &mut self,
        inst: &Inst,
        v: &Valu,
        start: usize,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.src(inst, 0)?;
        let selector = self.src(inst, 1)?;
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            return Err("a lane write");
        };
        let old = self.read_or_zero(inst, Reg::V(reg))?;
        self.allow_cross_lane(false)?;
        if self.local && !self.local_any {
            return Err("a lane write in a half-wave");
        }
        let lane = self.lane_selector(selector);
        let console = self.console_lane();
        let own = self.s.m.cmp(start, pred::EQ, console, lane);
        let c = self.cur;
        let written = self.s.m.select(c, own, a, old);
        self.write_int(inst, written, guard)
    }

    pub(super) fn lower_first_lane_read(
        &mut self,
        inst: &Inst,
        v: &Valu,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let read = match v.src.first() {
            Some(&Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)),
            _ => None,
        };
        let waterfall = &self.x.res.waterfall.reads;
        if inst
            .writes
            .first()
            .is_some_and(|w| waterfall.contains(&w.1))
            || read.is_some_and(|r| self.own_bits.alike.contains(&r))
        {
            let a = self.src(inst, 0)?;
            return self.write_int(inst, a, guard);
        }
        if self.from_scalars.reads.contains(&self.site)
            && let Some(&number) = read.and_then(|r| self.made.get(&r))
        {
            return self.write_int(inst, number, guard);
        }
        if self.replayed.reads.contains(&(self.cur_ir, self.site.1))
            && let Some(&number) = read.and_then(|r| self.free.get(&r))
        {
            return self.write_int(inst, number, guard);
        }
        let a = self.src(inst, 0)?;
        let alike = match v.src.first() {
            Some(Operand::Vector { .. }) => read.is_some_and(|r| match &self.alike {
                Some(found) => found.holds(r, self.cur_ir),
                None => self.uniform_values.contains(&r),
            }),
            _ => true,
        };
        if alike && self.alike.is_some() {
            return self.write_int(inst, a, guard);
        }
        let (mine, any) = self.first_lane(a, guard);
        let halves = matches!(self.exchange, Some((_, false, _))) && !self.local;
        let first = if halves && !alike {
            if !self.all_lanes(self.cur_ir) {
                return self.first_lane_where_some_run(inst, mine, guard);
            }
            self.first_lane_of_halves(mine, any, guard)
        } else {
            mine
        };
        let r = self.helper_reads_own(a, first);
        self.write_int(inst, r, guard)
    }

    fn first_lane_where_some_run(
        &mut self,
        inst: &Inst,
        mine: V,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let b = self.cur_ir;
        if self.round(b) {
            need(b);
            return Err(
                "a first-lane read in the test of a loop each lane leaves, where not every lane runs",
            );
        }
        if firstlane_own() {
            HAZARDS.set(HAZARDS.get() | FIRST_OWN);
            return self.write_int(inst, mine, guard);
        }
        fired("ALU-2");
        FIRST_REFUSED.set(true);
        need(b);
        Err("a first-lane read where not every lane runs")
    }

    fn first_lane_of_halves(&mut self, mine: V, any: V, guard: Option<V>) -> V {
        let c = self.cur;
        if guard.is_none() && crate::emit::shader_opt() & crate::emit::bitcode::opt::FIRST != 0 {
            return self.exchange_halves(c, mine).0;
        }
        let i32t = self.s.t.i32;
        let has = self.s.m.cast(c, Cast::ZExt, any, i32t);
        let [(low_has, high_has), (low, high)] = [has, mine].map(|x| self.exchange_halves(c, x));
        let zero = self.s.m.i32(0);
        let [in_low, in_high] = [low_has, high_has].map(|h| self.s.m.cmp(c, pred::NE, h, zero));
        [(in_high, high), (in_low, low)]
            .into_iter()
            .fold(low, |r, (has_lane, x)| self.s.m.select(c, has_lane, x, r))
    }
}
