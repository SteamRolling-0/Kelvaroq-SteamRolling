// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{Lower, MaskData, Why, mad64_carry, mad64_words, narrow16};
use super::dx;
use crate::emit::bitcode::{Attr, Bin, Cast, V, pred};
use crate::emit::fired;
use crate::emit::shader::flags;
use crate::gfx10::{Operand, Valu};
use crate::ir::{Inst, M0, Reg, Value};

const UNTRACKED_SELECT: Why = "a select on an untracked mask";

#[derive(Clone, Copy)]
pub(super) enum Shift64 {
    Left,
    Logical,
    Arithmetic,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Relative {
    Source,
    Destination,
    Both,
}

impl Lower<'_> {
    pub(super) fn lower_mad_u64(
        &mut self,
        inst: &Inst,
        v: &Valu,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.src(inst, 0)?;
        let b = self.src(inst, 1)?;
        let addend = self.int64_src(inst, 2)?;
        let i64t = self.s.m.int(64);
        self.s.flags |= flags::INT64;
        let c = self.cur;
        let a = self.s.m.cast(c, Cast::ZExt, a, i64t);
        let b = self.s.m.cast(c, Cast::ZExt, b, i64t);
        let product = self.s.m.bin(c, Bin::Mul, a, b);
        let sum = self.s.m.bin(c, Bin::Add, product, addend);
        let words = mad64_words();
        let wide_carry = (!words).then(|| self.s.m.cmp(c, pred::IULT, sum, addend));
        let reg = wide_destination(v)?;
        let (lo, hi) = self.split64(sum);
        let carry = match wide_carry {
            Some(carry) => carry,
            None => {
                let k32 = self.s.m.int_const(i64t, 32);
                let addend_high = self.s.m.bin(c, Bin::LShr, addend, k32);
                let i32t = self.s.t.i32;
                let addend_high = self.s.m.cast(c, Cast::Trunc, addend_high, i32t);
                mad64_carry(&mut narrow16::Emit(self), hi, addend_high)
            }
        };
        self.write(inst, Reg::V(reg), lo, guard);
        self.write(inst, Reg::V(reg + 1), hi, guard);
        if words
            && let Some(Operand::Scalar { code, .. }) = v.carry
            && inst.write(Reg::S(code)).is_some()
        {
            fired("MV-MAD64");
        }
        self.record_carry_bit(inst, v, carry);
        Ok(())
    }

    pub(super) fn lower_shift64(
        &mut self,
        inst: &Inst,
        v: &Valu,
        shift: Shift64,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let op = match shift {
            Shift64::Left => Bin::Shl,
            Shift64::Logical => Bin::LShr,
            Shift64::Arithmetic => Bin::AShr,
        };
        let count = self.src(inst, 0)?;
        let x = self.int64_src(inst, 1)?;
        let i64t = self.s.m.int(64);
        let six_bits = self.s.m.i32(63);
        let c = self.cur;
        let count = self.s.m.bin(c, Bin::And, count, six_bits);
        let count = self.s.m.cast(c, Cast::ZExt, count, i64t);
        let shifted = self.s.m.bin(c, op, x, count);
        let reg = wide_destination(v)?;
        let (lo, hi) = self.split64(shifted);
        for (k, half) in [(0, lo), (1, hi)] {
            self.write(inst, Reg::V(reg + k), half, guard);
        }
        Ok(())
    }

    pub(super) fn lower_first_bit_high(
        &mut self,
        inst: &Inst,
        signed: bool,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.src(inst, 0)?;
        let op = if signed {
            dx::FIRSTBIT_SHI
        } else {
            dx::FIRSTBIT_HI
        };
        let (c, i32t) = (self.cur, self.s.t.i32);
        let r = self
            .s
            .op(c, "unaryBits.i32", Attr::ReadNone, i32t, op, &[a]);
        self.write_int(inst, r, guard)
    }

    pub(super) fn lower_vector_move(
        &mut self,
        inst: &Inst,
        v: &Valu,
        guard: Option<V>,
    ) -> Result<(), Why> {
        if v.abs != 0 || v.neg != 0 || v.clamp || v.omod != 0 {
            let f = self.float_src(inst, 0)?;
            return self.write_float(inst, f, guard);
        }
        let x = self.src(inst, 0)?;
        self.write_int(inst, x, guard)
    }

    pub(super) fn lower_vector_swap(
        &mut self,
        inst: &Inst,
        v: &Valu,
        guard: Option<V>,
    ) -> Result<(), Why> {
        const SWAP: Why = "v_swap_b32";
        let (Some(&Operand::Vector { reg: from, .. }), Some(Operand::Vector { reg: to, .. })) =
            (v.src.first(), v.dst)
        else {
            return Err(SWAP);
        };
        let target = inst.read(Reg::V(to)).ok_or(SWAP)?;
        let target = self.i32_of(target)?;
        let source = inst.read(Reg::V(from)).ok_or(SWAP)?;
        let source = self.i32_of(source)?;
        self.write_placed(inst, Reg::V(to), source, guard);
        if to != from {
            self.write_placed(inst, Reg::V(from), target, guard);
        }
        Ok(())
    }

    pub(super) fn lower_relative_move(
        &mut self,
        inst: &Inst,
        v: &Valu,
        relative: Relative,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let m0 = inst.read(Reg::S(M0)).ok_or("M0")?;
        let m0 = self.i32_of(m0)?;
        let (Some(&Operand::Vector { reg: from, .. }), Some(Operand::Vector { reg: to, .. })) =
            (v.src.first(), v.dst)
        else {
            return Err("an M0-relative move");
        };
        let value = if relative == Relative::Destination {
            self.src(inst, 0)?
        } else {
            let mut picked = self.s.m.i32(0);
            for k in 0..=255 - from {
                let Some(read) = inst.read(Reg::V(from + k)) else {
                    break;
                };
                let x = self.i32_of(read)?;
                let index = self.s.m.i32(u32::from(k));
                let c = self.cur;
                let here = self.s.m.cmp(c, pred::EQ, m0, index);
                picked = self.s.m.select(c, here, x, picked);
            }
            picked
        };
        if relative == Relative::Source {
            return self.write_int(inst, value, guard);
        }
        for k in 0..=255 - to {
            let reg = Reg::V(to + k);
            if inst.write(reg).is_none() {
                break;
            }
            let old = self.read_or_zero(inst, reg)?;
            let index = self.s.m.i32(u32::from(k));
            let c = self.cur;
            let here = self.s.m.cmp(c, pred::EQ, m0, index);
            let x = self.s.m.select(c, here, value, old);
            self.write_placed(inst, reg, x, guard);
        }
        Ok(())
    }

    pub(super) fn lower_vector_carry(
        &mut self,
        inst: &Inst,
        v: &Valu,
        start: usize,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let name = inst.name();
        let mut a = self.src(inst, 0)?;
        let mut b = self.src(inst, 1)?;
        if name.contains("subrev") {
            (a, b) = (b, a);
        }
        let carry_in = if name.ends_with("_ci_u32") {
            let mask = match v.src.get(2) {
                Some(&Operand::Scalar { code, .. }) => inst.read(Reg::S(code)),
                _ => None,
            };
            let lanes = mask
                .and_then(|m| self.x.st.masks.get(&m).copied())
                .ok_or("a carry-in from an untracked mask")?;
            Some(self.boolean(lanes, start)?)
        } else {
            None
        };
        let subtract = !name.starts_with("v_add");
        let (r, carry) = self.add_with_carry(start, subtract, a, b, carry_in);
        self.write_int(inst, r, guard)?;
        self.record_carry_bit(inst, v, carry);
        Ok(())
    }

    pub(super) fn lower_mask_select(
        &mut self,
        inst: &Inst,
        v: &Valu,
        start: usize,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let mask_code = match v.src.get(2) {
            Some(&Operand::Scalar { code, .. }) => Some(code),
            _ => None,
        };
        let mask = mask_code.and_then(|code| inst.read(Reg::S(code)));
        let replayed = mask
            .filter(|m| self.free_mode && self.free_masks.contains(m))
            .and_then(|m| self.lane_bits.get(&m).copied());
        if replayed.is_none() {
            self.free_mode = false;
        }
        let condition = match replayed {
            Some(bit) => bit,
            None => self.mask_select_bit(inst, mask, mask_code, start)?,
        };
        let c = self.cur;
        if v.abs != 0 || v.neg != 0 {
            let a = self.float_src(inst, 0)?;
            let b = self.float_src(inst, 1)?;
            let r = self.s.m.select(c, condition, b, a);
            return self.write_float(inst, r, guard);
        }
        let a = self.src(inst, 0)?;
        let b = self.src(inst, 1)?;
        let r = self.s.m.select(c, condition, b, a);
        self.write_int(inst, r, guard)
    }

    fn mask_select_bit(
        &mut self,
        inst: &Inst,
        mask: Option<Value>,
        code: Option<u8>,
        start: usize,
    ) -> Result<V, Why> {
        if let Some(lanes) = mask.and_then(|m| self.x.st.masks.get(&m).copied()) {
            return self.boolean(lanes, start);
        }
        if self.mask_data != MaskData::Console {
            return Err(UNTRACKED_SELECT);
        }
        if self.local {
            return Err("a constant lane mask in a half-wave");
        }
        let mask = mask.ok_or(UNTRACKED_SELECT)?;
        let lo = self.i32_of(mask).map_err(|_| UNTRACKED_SELECT)?;
        let hi = match code {
            Some(code) if self.x.native.wave64 => {
                let high = inst.read(Reg::S(code + 1)).ok_or(UNTRACKED_SELECT)?;
                Some(self.i32_of(high).map_err(|_| UNTRACKED_SELECT)?)
            }
            _ => None,
        };
        self.allow_cross_lane(false)?;
        Ok(self.numeric_mask_bit(start, lo, hi))
    }
}

fn wide_destination(v: &Valu) -> Result<u8, Why> {
    match v.dst {
        Some(Operand::Vector { reg, .. }) => Ok(reg),
        _ => Err("a 64-bit result"),
    }
}
