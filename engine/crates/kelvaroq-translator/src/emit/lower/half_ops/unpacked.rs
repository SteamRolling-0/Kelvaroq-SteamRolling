// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::vector_ops::{ONE, dx};
use super::super::{Lower, Why};
use crate::emit::bitcode::{Bin, Cast, Module, V, pred};
use crate::emit::fired;
use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Inst, Reg};

const INTEGER_MODIFIERS: Why = "modifiers on a 16-bit integer operation";

#[derive(Clone, Copy)]
pub(super) enum HalfOp {
    Widen,
    Narrow,
    Pair(Pair),
    Triple(Triple),
    Single(Single),
    Truncate { signed: bool },
    Normalize { signed: bool },
    Integer(Integer),
}

#[derive(Clone, Copy)]
pub(super) enum Pair {
    Add,
    Sub,
    SubRev,
    Mul,
    Max,
    Min,
}

#[derive(Clone, Copy)]
pub(super) enum Triple {
    Fma,
    Fmac,
    Mad,
    Mac,
    Max3,
    Min3,
    Med3,
}

#[derive(Clone, Copy)]
pub(super) enum Single {
    FromUnsigned,
    FromSigned,
    Reciprocal,
    Dx(u32),
    Fraction,
    Turns { cosine: bool },
}

#[derive(Clone, Copy)]
pub(super) enum Integer {
    Add,
    Sub,
    SubRev,
    MulLo,
    ShiftLeft,
    ShiftRight,
    ShiftArithmetic,
    Max { signed: bool },
    Min { signed: bool },
}

impl Integer {
    fn signed(self) -> bool {
        matches!(
            self,
            Self::ShiftArithmetic | Self::Max { signed: true } | Self::Min { signed: true }
        )
    }
}

impl HalfOp {
    pub(super) fn of(name: &str) -> Option<Self> {
        Some(match name {
            "v_cvt_f32_f16" => Self::Widen,
            "v_cvt_f16_f32" => Self::Narrow,
            "v_add_f16" => Self::Pair(Pair::Add),
            "v_sub_f16" => Self::Pair(Pair::Sub),
            "v_subrev_f16" => Self::Pair(Pair::SubRev),
            "v_mul_f16" => Self::Pair(Pair::Mul),
            "v_max_f16" => Self::Pair(Pair::Max),
            "v_min_f16" => Self::Pair(Pair::Min),
            "v_fma_f16" => Self::Triple(Triple::Fma),
            "v_fmac_f16" => Self::Triple(Triple::Fmac),
            "v_mad_f16" => Self::Triple(Triple::Mad),
            "v_mac_f16" => Self::Triple(Triple::Mac),
            "v_max3_f16" => Self::Triple(Triple::Max3),
            "v_min3_f16" => Self::Triple(Triple::Min3),
            "v_med3_f16" => Self::Triple(Triple::Med3),
            "v_cvt_f16_u16" => Self::Single(Single::FromUnsigned),
            "v_cvt_f16_i16" => Self::Single(Single::FromSigned),
            "v_rcp_f16" => Self::Single(Single::Reciprocal),
            "v_sqrt_f16" => Self::Single(Single::Dx(dx::SQRT)),
            "v_rsq_f16" => Self::Single(Single::Dx(dx::RSQRT)),
            "v_log_f16" => Self::Single(Single::Dx(dx::LOG)),
            "v_exp_f16" => Self::Single(Single::Dx(dx::EXP)),
            "v_trunc_f16" => Self::Single(Single::Dx(dx::ROUND_Z)),
            "v_floor_f16" => Self::Single(Single::Dx(dx::ROUND_NI)),
            "v_ceil_f16" => Self::Single(Single::Dx(dx::ROUND_PI)),
            "v_rndne_f16" => Self::Single(Single::Dx(dx::ROUND_NE)),
            "v_fract_f16" => Self::Single(Single::Fraction),
            "v_sin_f16" => Self::Single(Single::Turns { cosine: false }),
            "v_cos_f16" => Self::Single(Single::Turns { cosine: true }),
            "v_cvt_u16_f16" => Self::Truncate { signed: false },
            "v_cvt_i16_f16" => Self::Truncate { signed: true },
            "v_cvt_norm_u16_f16" => Self::Normalize { signed: false },
            "v_cvt_norm_i16_f16" => Self::Normalize { signed: true },
            "v_add_nc_u16" => Self::Integer(Integer::Add),
            "v_sub_nc_u16" => Self::Integer(Integer::Sub),
            "v_subrev_nc_u16" => Self::Integer(Integer::SubRev),
            "v_mul_lo_u16" => Self::Integer(Integer::MulLo),
            "v_lshlrev_b16" => Self::Integer(Integer::ShiftLeft),
            "v_lshrrev_b16" => Self::Integer(Integer::ShiftRight),
            "v_ashrrev_i16" => Self::Integer(Integer::ShiftArithmetic),
            "v_max_u16" => Self::Integer(Integer::Max { signed: false }),
            "v_max_i16" => Self::Integer(Integer::Max { signed: true }),
            "v_min_u16" => Self::Integer(Integer::Min { signed: false }),
            "v_min_i16" => Self::Integer(Integer::Min { signed: true }),
            _ => return None,
        })
    }
}

impl Lower<'_> {
    pub(super) fn lower_unpacked(
        &mut self,
        inst: &Inst,
        op: HalfOp,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a 16-bit operation outside the vector ALU")
        };
        match op {
            HalfOp::Widen => {
                let f = self.half_float(inst, 0)?;
                self.write_float(inst, f, guard)
            }
            HalfOp::Narrow => {
                let f = self.float_src(inst, 0)?;
                self.write_half_float(inst, f, guard)
            }
            HalfOp::Pair(op) => {
                let a = self.half_float(inst, 0)?;
                let b = self.half_float(inst, 1)?;
                let c = self.cur;
                let r = match op {
                    Pair::Add => self.s.m.bin(c, Bin::Add, a, b),
                    Pair::Sub => self.s.m.bin(c, Bin::Sub, a, b),
                    Pair::SubRev => self.s.m.bin(c, Bin::Sub, b, a),
                    Pair::Mul => self.s.m.bin(c, Bin::Mul, a, b),
                    Pair::Max => self.max_min(true, a, b),
                    Pair::Min => self.max_min(false, a, b),
                };
                self.write_half_float(inst, r, guard)
            }
            HalfOp::Triple(op) => {
                let r = self.half_triple(inst, v, op)?;
                self.write_half_float(inst, r, guard)
            }
            HalfOp::Single(op) => {
                let r = self.half_single(inst, op)?;
                self.write_half_float(inst, r, guard)
            }
            HalfOp::Truncate { signed } => {
                let r = self.half_to_integer(inst, v, signed)?;
                self.write_half(inst, r, guard)
            }
            HalfOp::Normalize { signed } => {
                let r = self.half_to_normalized(inst, v, signed)?;
                self.write_half(inst, r, guard)
            }
            HalfOp::Integer(op) => {
                let r = self.half_integer(inst, v, op)?;
                self.write_half(inst, r, guard)
            }
        }
    }

    fn half_triple(&mut self, inst: &Inst, v: &Valu, op: Triple) -> Result<V, Why> {
        let a = self.half_float(inst, 0)?;
        let b = self.half_float(inst, 1)?;
        let third = match op {
            Triple::Fmac | Triple::Mac => self.half_accumulator(inst, v)?,
            _ => self.half_float(inst, 2)?,
        };
        Ok(match op {
            Triple::Fma | Triple::Fmac => self.fma16(a, b, third),
            Triple::Mad | Triple::Mac => self.fmad(a, b, third),
            Triple::Max3 | Triple::Min3 => {
                let max = matches!(op, Triple::Max3);
                let two = self.max_min(max, a, b);
                self.max_min(max, two, third)
            }
            Triple::Med3 => self.med3(a, b, third),
        })
    }

    fn half_accumulator(&mut self, inst: &Inst, v: &Valu) -> Result<V, Why> {
        let held = match v.dst {
            Some(Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)),
            _ => None,
        };
        let mut bits = self.i32_of(held.ok_or("an accumulator")?)?;
        let c = self.cur;
        if v.opsel >> 3 & 1 != 0 {
            let k16 = self.s.m.i32(16);
            bits = self.s.m.bin(c, Bin::LShr, bits, k16);
        }
        let (abs, neg) = (v.abs >> 2 & 1 != 0, v.neg >> 2 & 1 != 0);
        let keep = self.s.m.i32(if abs { 0x7FFF } else { 0xFFFF });
        bits = self.s.m.bin(c, Bin::And, bits, keep);
        if neg {
            let sign = self.s.m.i32(0x8000);
            bits = self.s.m.bin(c, Bin::Xor, bits, sign);
        }
        if abs || neg {
            fired("ALU-10");
        }
        Ok(self.widen_f16(bits))
    }

    fn half_single(&mut self, inst: &Inst, op: Single) -> Result<V, Why> {
        let f32t = self.s.t.f32;
        match op {
            Single::FromUnsigned => {
                let x = self.half_bits(inst, 0)?;
                let c = self.cur;
                Ok(self.s.m.cast(c, Cast::UiToFp, x, f32t))
            }
            Single::FromSigned => {
                let x = self.half_bits(inst, 0)?;
                let k16 = self.s.m.i32(16);
                let x = self.extend_half_sign(x, k16);
                let c = self.cur;
                Ok(self.s.m.cast(c, Cast::SiToFp, x, f32t))
            }
            Single::Reciprocal => {
                let a = self.half_float(inst, 0)?;
                let one = self.s.m.f32(ONE);
                let c = self.cur;
                Ok(self.s.m.bin(c, Bin::SDiv, one, a))
            }
            Single::Dx(code) => {
                let a = self.half_float(inst, 0)?;
                Ok(self.unary(code, a))
            }
            Single::Fraction => {
                let a = self.half_float(inst, 0)?;
                Ok(self.fraction_below_one(a, 0x3F7F_F000, 0x3F7F_E000))
            }
            Single::Turns { cosine } => {
                let a = self.half_float(inst, 0)?;
                Ok(self.sine_of_turns(a, cosine))
            }
        }
    }

    fn half_to_integer(&mut self, inst: &Inst, v: &Valu, signed: bool) -> Result<V, Why> {
        if v.clamp || v.omod != 0 {
            return Err(INTEGER_MODIFIERS);
        }
        let a = self.half_float(inst, 0)?;
        let (least, most) = if signed {
            (0xC700_0000, 0x46FF_FE00)
        } else {
            (0, 0x477F_FF00)
        };
        let least = self.s.m.f32(least);
        let most = self.s.m.f32(most);
        let held = self.binary(dx::FMAX, a, least);
        let held = self.binary(dx::FMIN, held, most);
        let (c, i32t) = (self.cur, self.s.t.i32);
        let r = self.s.m.cast(c, Cast::FpToSi, held, i32t);
        let nan = self.s.m.cmp(c, pred::UNO, a, a);
        let zero = self.s.m.i32(0);
        Ok(self.s.m.select(c, nan, zero, r))
    }

    fn half_to_normalized(&mut self, inst: &Inst, v: &Valu, signed: bool) -> Result<V, Why> {
        if v.clamp || v.omod != 0 {
            return Err(INTEGER_MODIFIERS);
        }
        let mut h = self.half_bits(inst, 0)?;
        let c = self.cur;
        if v.abs & 1 != 0 {
            let magnitude = self.s.m.i32(0x7FFF);
            h = self.s.m.bin(c, Bin::And, h, magnitude);
        }
        if v.neg & 1 != 0 {
            let sign = self.s.m.i32(0x8000);
            h = self.s.m.bin(c, Bin::Xor, h, sign);
        }
        let scale = if signed { 0x7FFF } else { 0xFFFF };
        let [
            zero,
            one,
            k10,
            magnitude,
            k15,
            fraction_mask,
            hidden,
            k25,
            k24,
            scale,
        ] = [0, 1, 10, 0x7FFF, 15, 0x3FF, 0x400, 25, 24, scale].map(|k| self.s.m.i32(k));
        let [f16_one, f16_infinity, low] = [0x3C00, 0x7C00, 0xFFFF].map(|k| self.s.m.i32(k));
        let m = &mut self.s.m;
        let h_mag = m.bin(c, Bin::And, h, magnitude);
        let sign = m.bin(c, Bin::LShr, h, k15);
        let negative = m.cmp(c, pred::NE, sign, zero);
        let exponent = m.bin(c, Bin::LShr, h_mag, k10);
        let fraction = m.bin(c, Bin::And, h_mag, fraction_mask);
        let normal = m.bin(c, Bin::Or, fraction, hidden);
        let subnormal = m.cmp(c, pred::EQ, exponent, zero);
        let significand = m.select(c, subnormal, fraction, normal);
        let normal_shift = m.bin(c, Bin::Sub, k25, exponent);
        let shift = m.select(c, subnormal, k24, normal_shift);
        let product = m.bin(c, Bin::Mul, significand, scale);
        let rounded = shift_to_nearest_even(m, c, (product, shift), (one, zero));
        let r = [
            (pred::IUGE, f16_one, scale),
            (pred::IUGT, f16_infinity, zero),
        ]
        .into_iter()
        .fold(rounded, |r, (p, limit, value)| {
            let past = m.cmp(c, p, h_mag, limit);
            m.select(c, past, value, r)
        });
        let r = if signed {
            let negated = m.bin(c, Bin::Sub, zero, r);
            m.select(c, negative, negated, r)
        } else {
            m.select(c, negative, zero, r)
        };
        Ok(m.bin(c, Bin::And, r, low))
    }

    fn half_integer(&mut self, inst: &Inst, v: &Valu, op: Integer) -> Result<V, Why> {
        if v.clamp || v.omod != 0 || v.abs != 0 || v.neg != 0 {
            return Err(INTEGER_MODIFIERS);
        }
        let mut a = self.half_bits(inst, 0)?;
        let mut b = self.half_bits(inst, 1)?;
        let k16 = self.s.m.i32(16);
        if op.signed() {
            a = self.extend_half_sign(a, k16);
            b = self.extend_half_sign(b, k16);
        }
        let k15 = self.s.m.i32(15);
        Ok(self.half_integer_op(op, a, b, (k16, k15)))
    }

    pub(super) fn half_integer_op(&mut self, op: Integer, a: V, b: V, k: (V, V)) -> V {
        let (k16, k15) = k;
        let c = self.cur;
        let shift = |l: &mut Self, by: Bin| {
            let count = l.s.m.bin(c, Bin::And, a, k15);
            l.s.m.bin(c, by, b, count)
        };
        let choose = |l: &mut Self, p: u8| {
            let pick = l.s.m.cmp(c, p, a, b);
            l.s.m.select(c, pick, a, b)
        };
        match op {
            Integer::Add => self.s.m.bin(c, Bin::Add, a, b),
            Integer::Sub => self.s.m.bin(c, Bin::Sub, a, b),
            Integer::SubRev => self.s.m.bin(c, Bin::Sub, b, a),
            Integer::MulLo => self.s.m.bin(c, Bin::Mul, a, b),
            Integer::ShiftLeft => shift(self, Bin::Shl),
            Integer::ShiftRight => shift(self, Bin::LShr),
            Integer::ShiftArithmetic => {
                let count = self.s.m.bin(c, Bin::And, a, k15);
                let b = self.extend_half_sign(b, k16);
                self.s.m.bin(c, Bin::AShr, b, count)
            }
            Integer::Max { signed } => choose(self, if signed { pred::SGT } else { pred::IUGT }),
            Integer::Min { signed } => choose(self, if signed { pred::SLT } else { pred::IULT }),
        }
    }
}

fn shift_to_nearest_even(m: &mut Module, c: usize, (x, by): (V, V), units: (V, V)) -> V {
    let (one, zero) = units;
    let whole = m.bin(c, Bin::LShr, x, by);
    let unit = m.bin(c, Bin::Shl, one, by);
    let dropped_mask = m.bin(c, Bin::Sub, unit, one);
    let dropped = m.bin(c, Bin::And, x, dropped_mask);
    let half = m.bin(c, Bin::LShr, unit, one);
    let [over_half, at_half] = [pred::IUGT, pred::EQ].map(|p| m.cmp(c, p, dropped, half));
    let last = m.bin(c, Bin::And, whole, one);
    let odd = m.cmp(c, pred::NE, last, zero);
    let tie_to_even = m.bin(c, Bin::And, at_half, odd);
    let up = m.bin(c, Bin::Or, over_half, tie_to_even);
    let step = m.select(c, up, one, zero);
    m.bin(c, Bin::Add, whole, step)
}
