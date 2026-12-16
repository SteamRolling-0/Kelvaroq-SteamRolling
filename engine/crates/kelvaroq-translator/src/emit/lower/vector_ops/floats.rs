// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::values::MISSING_OPERAND;
use super::super::{Lower, Why, rounding_reads};
use super::{ONE, dx};
use crate::emit::bitcode::{Bin, Cast, V, pred};
use crate::emit::exact::{self, Piece};
use crate::emit::fired;
use crate::gfx10::{Operand, Valu};
use crate::ir::{Inst, Reg, VCC};

const TWO_TO_64: u32 = 0x5F80_0000;
const TWO_TO_MINUS_64: u32 = 0x1F80_0000;
const SIGN: u32 = 0x8000_0000;
const MAGNITUDE: u32 = 0x7FFF_FFFF;
const INFINITY: u32 = 0x7F80_0000;
const QUIET: u32 = 0x0040_0000;
const TWO: u32 = 0x4000_0000;

#[derive(Clone, Copy)]
pub(super) enum Pair {
    Add,
    Sub,
    SubRev,
    Mul,
    Legacy,
    Max,
    Min,
}

#[derive(Clone, Copy)]
pub(super) enum Fused {
    Fma,
    Mad,
    MadLegacy,
}

#[derive(Clone, Copy)]
pub(super) enum Accumulate {
    Fmac,
    Mac,
    MacLegacy,
}

#[derive(Clone, Copy)]
pub(super) enum ThreeWay {
    Max,
    Min,
    Median,
}

#[derive(Clone, Copy)]
pub(super) enum Division {
    Scale,
    Fmas,
    Fixup,
}

#[derive(Clone, Copy)]
pub(super) enum Cube {
    Face,
    S,
    T,
    Major,
}

#[derive(Clone, Copy)]
pub(super) enum OneSource {
    Dx(u32),
    Fraction,
    Turns { cosine: bool },
}

#[derive(Clone, Copy)]
pub(super) enum ToInt {
    Signed,
    Unsigned,
    Floor,
    Nearest,
}

#[derive(Clone, Copy)]
pub(super) enum ToFloat {
    Signed,
    Unsigned,
    Byte(u32),
    Double,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mix {
    Single,
    Low,
    High,
}

impl Lower<'_> {
    pub(super) fn lower_float_pair(
        &mut self,
        inst: &Inst,
        op: Pair,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.float_src(inst, 0)?;
        let b = self.float_src(inst, 1)?;
        let c = self.cur;
        let r = match op {
            Pair::Add => self.s.m.bin(c, Bin::Add, a, b),
            Pair::Sub => self.s.m.bin(c, Bin::Sub, a, b),
            Pair::SubRev => self.s.m.bin(c, Bin::Sub, b, a),
            Pair::Mul => self.s.m.bin(c, Bin::Mul, a, b),
            Pair::Legacy => self.legacy_product(inst, a, b),
            Pair::Max => self.max_min(true, a, b),
            Pair::Min => self.max_min(false, a, b),
        };
        self.write_float(inst, r, guard)
    }

    pub(super) fn lower_float_fma(
        &mut self,
        inst: &Inst,
        op: Fused,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.float_src(inst, 0)?;
        let b = self.float_src(inst, 1)?;
        let addend = self.float_src(inst, 2)?;
        let r = match op {
            Fused::Fma => self.fmad(a, b, addend),
            Fused::Mad => self.multiply_then_add(inst, false, (a, b), addend),
            Fused::MadLegacy => self.multiply_then_add(inst, true, (a, b), addend),
        };
        self.write_float(inst, r, guard)
    }

    fn multiply_then_add(&mut self, inst: &Inst, legacy: bool, (a, b): (V, V), addend: V) -> V {
        let product = if legacy {
            self.legacy_product(inst, a, b)
        } else {
            let c = self.cur;
            self.s.m.bin(c, Bin::Mul, a, b)
        };
        let c = self.cur;
        self.s.m.bin(c, Bin::Add, product, addend)
    }

    pub(super) fn lower_float_accumulate(
        &mut self,
        inst: &Inst,
        v: &Valu,
        op: Accumulate,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.float_src(inst, 0)?;
        let b = self.float_src(inst, 1)?;
        let held = match v.dst {
            Some(Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)),
            _ => None,
        };
        let mut addend = self.float_of(held.ok_or("an accumulator")?)?;
        if v.abs >> 2 & 1 != 0 {
            fired("ALU-10");
            addend = self.unary(dx::FABS, addend);
        }
        if v.neg >> 2 & 1 != 0 {
            fired("ALU-10");
            addend = self.flip_float_sign(addend);
        }
        let r = match op {
            Accumulate::Fmac => self.fmad(a, b, addend),
            Accumulate::Mac => self.multiply_then_add(inst, false, (a, b), addend),
            Accumulate::MacLegacy => self.multiply_then_add(inst, true, (a, b), addend),
        };
        self.write_float(inst, r, guard)
    }

    pub(super) fn lower_float_three_way(
        &mut self,
        inst: &Inst,
        op: ThreeWay,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.float_src(inst, 0)?;
        let b = self.float_src(inst, 1)?;
        let third = self.float_src(inst, 2)?;
        let r = match op {
            ThreeWay::Max | ThreeWay::Min => {
                let max = matches!(op, ThreeWay::Max);
                let two = self.max_min(max, a, b);
                self.max_min(max, two, third)
            }
            ThreeWay::Median => self.med3(a, b, third),
        };
        self.write_float(inst, r, guard)
    }

    pub(super) fn lower_division_step(
        &mut self,
        inst: &Inst,
        v: &Valu,
        step: Division,
        start: usize,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let first = self.float_src(inst, 0)?;
        let second = self.float_src(inst, 1)?;
        let third = self.float_src(inst, 2)?;
        match step {
            Division::Scale => {
                let (r, flag) = self.division_scale(first, second, third);
                self.write_float(inst, r, guard)?;
                self.record_carry_bit(inst, v, flag);
                Ok(())
            }
            Division::Fmas => {
                let lanes = inst
                    .read(Reg::S(VCC))
                    .and_then(|m| self.x.st.masks.get(&m).copied())
                    .ok_or("v_div_fmas_f32 without VCC")?;
                let vcc = self.boolean(lanes, start)?;
                let r = self.division_fmas(first, second, third, vcc);
                self.write_float(inst, r, guard)
            }
            Division::Fixup => {
                let r = self.division_fixup(first, second, third);
                self.write_float(inst, r, guard)
            }
        }
    }

    fn division_scale(&mut self, a: V, denominator: V, numerator: V) -> (V, V) {
        let c = self.cur;
        let [a_bits, n_bits, d_bits] = [a, numerator, denominator].map(|f| self.as_int(f));
        let [k23, field, magnitude, zero, huge, gap] =
            [23, 0xFF, MAGNITUDE, 0, 232, 96].map(|k| self.s.m.i32(k));
        let m = &mut self.s.m;
        let [n_exp, d_exp] = [n_bits, d_bits].map(|x| {
            let high = m.bin(c, Bin::LShr, x, k23);
            m.bin(c, Bin::And, high, field)
        });
        let [n_mag, d_mag] = [n_bits, d_bits].map(|x| m.bin(c, Bin::And, x, magnitude));
        let [n_zero, d_zero] = [n_mag, d_mag].map(|x| m.cmp(c, pred::EQ, x, zero));
        let any_zero = m.bin(c, Bin::Or, n_zero, d_zero);
        let [n_full, d_full] = [n_exp, d_exp].map(|e| m.cmp(c, pred::EQ, e, field));
        let any_full = m.bin(c, Bin::Or, n_full, d_full);
        let special = m.bin(c, Bin::Or, any_full, any_zero);
        let of_denominator = m.cmp(c, pred::EQ, a_bits, d_bits);
        let spread = m.bin(c, Bin::Sub, d_exp, n_exp);
        let [[d_tiny, d_huge], [n_low, n_huge]] = [d_exp, n_exp]
            .map(|e| [(pred::IULE, k23), (pred::IUGE, huge)].map(|(p, k)| m.cmp(c, p, e, k)));
        let wide = m.cmp(c, pred::SGE, spread, gap);
        let yes = m.bool(true);
        let d_not_huge = m.bin(c, Bin::Xor, d_huge, yes);
        let wide = m.bin(c, Bin::And, wide, d_not_huge);
        let n_tiny = m.bin(c, Bin::Or, n_low, wide);
        let pairs = [(d_tiny, n_tiny), (d_huge, n_huge)];
        let [raise, lower] = pairs.map(|(d, n)| m.select(c, of_denominator, d, n));
        let ordinary = m.bin(c, Bin::Xor, special, yes);
        let [up, down] = [raise, lower].map(|x| m.bin(c, Bin::And, x, ordinary));
        let [tiny_apart, huge_apart] = pairs.map(|(d, n)| m.bin(c, Bin::Xor, d, n));
        let apart = m.bin(c, Bin::Or, tiny_apart, huge_apart);
        let flagged = m.select(c, of_denominator, apart, raise);
        let flag = m.bin(c, Bin::And, flagged, ordinary);
        let scales = [TWO_TO_64, TWO_TO_MINUS_64].map(|k| m.f32(k));
        let [a_up, a_down] = scales.map(|k| m.bin(c, Bin::Mul, a, k));
        let scaled = [(down, a_down), (up, a_up)]
            .into_iter()
            .fold(a, |r, (on, x)| m.select(c, on, x, r));
        let quiet_nan = m.f32(INFINITY | QUIET);
        (m.select(c, any_zero, quiet_nan, scaled), flag)
    }

    fn division_fmas(&mut self, a: V, b: V, addend: V, vcc: V) -> V {
        let sum = self.fmad(a, b, addend);
        let c = self.cur;
        let bits = self.as_int(addend);
        let [k23, field, middle] = [23, 0xFF, 128].map(|k| self.s.m.i32(k));
        let exponent = self.s.m.bin(c, Bin::LShr, bits, k23);
        let exponent = self.s.m.bin(c, Bin::And, exponent, field);
        let high = self.s.m.cmp(c, pred::IUGE, exponent, middle);
        let [scale_up, scale_down] = [TWO_TO_64, TWO_TO_MINUS_64].map(|k| self.s.m.f32(k));
        let scale = self.s.m.select(c, high, scale_up, scale_down);
        let scaled = self.s.m.bin(c, Bin::Mul, sum, scale);
        self.s.m.select(c, vcc, scaled, sum)
    }

    fn division_fixup(&mut self, q: V, denominator: V, numerator: V) -> V {
        let c = self.cur;
        let [q_bits, d_bits, n_bits] = [q, denominator, numerator].map(|f| self.as_int(f));
        let [sign_bit, magnitude, infinity, quiet, invalid_nan, zero] =
            [SIGN, MAGNITUDE, INFINITY, QUIET, 0xFFC0_0000, 0].map(|k| self.s.m.i32(k));
        let m = &mut self.s.m;
        let signs = m.bin(c, Bin::Xor, n_bits, d_bits);
        let sign = m.bin(c, Bin::And, signs, sign_bit);
        let q_mag = m.bin(c, Bin::And, q_bits, magnitude);
        let d_mag = m.bin(c, Bin::And, d_bits, magnitude);
        let n_mag = m.bin(c, Bin::And, n_bits, magnitude);
        let q_nan = m.cmp(c, pred::IUGT, q_mag, infinity);
        let d_nan = m.cmp(c, pred::IUGT, d_mag, infinity);
        let n_nan = m.cmp(c, pred::IUGT, n_mag, infinity);
        let d_inf = m.cmp(c, pred::EQ, d_mag, infinity);
        let n_inf = m.cmp(c, pred::EQ, n_mag, infinity);
        let d_zero = m.cmp(c, pred::EQ, d_mag, zero);
        let n_zero = m.cmp(c, pred::EQ, n_mag, zero);
        let both_inf = m.bin(c, Bin::And, n_inf, d_inf);
        let both_zero = m.bin(c, Bin::And, n_zero, d_zero);
        let invalid = m.bin(c, Bin::Or, both_inf, both_zero);
        let to_infinity = m.bin(c, Bin::Or, n_inf, d_zero);
        let to_zero = m.bin(c, Bin::Or, d_inf, n_zero);
        let signed_q = m.bin(c, Bin::Or, sign, q_mag);
        let signed_inf = m.bin(c, Bin::Or, sign, infinity);
        let n_quiet = m.bin(c, Bin::Or, n_bits, quiet);
        let d_quiet = m.bin(c, Bin::Or, d_bits, quiet);
        let cases = [
            (to_zero, sign),
            (to_infinity, signed_inf),
            (invalid, invalid_nan),
            (d_nan, d_quiet),
            (n_nan, n_quiet),
        ];
        let first = m.select(c, q_nan, signed_inf, signed_q);
        let r = cases
            .into_iter()
            .fold(first, |r, (on, x)| m.select(c, on, x, r));
        self.as_float(r)
    }

    pub(super) fn lower_cube_coordinate(
        &mut self,
        inst: &Inst,
        part: Cube,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let x = self.float_src(inst, 0)?;
        let y = self.float_src(inst, 1)?;
        let z = self.float_src(inst, 2)?;
        let ax = self.unary(dx::FABS, x);
        let ay = self.unary(dx::FABS, y);
        let az = self.unary(dx::FABS, z);
        let c = self.cur;
        let z_over_x = self.s.m.cmp(c, pred::OGE, az, ax);
        let z_over_y = self.s.m.cmp(c, pred::OGE, az, ay);
        let z_major = self.s.m.bin(c, Bin::And, z_over_x, z_over_y);
        let y_major = self.s.m.cmp(c, pred::OGE, ay, ax);
        let zero = self.s.m.f32(0);
        let axes = (z_major, y_major);
        let negative = |l: &mut Self, f: V| l.s.m.cmp(c, pred::OLT, f, zero);
        let r = match part {
            Cube::Face => {
                let (nz, ny, nx) = (negative(self, z), negative(self, y), negative(self, x));
                let [five, four, three, two, one, nought] =
                    [0x40A0_0000, 0x4080_0000, 0x4040_0000, TWO, ONE, 0].map(|k| self.s.m.f32(k));
                let zf = self.s.m.select(c, nz, five, four);
                let yf = self.s.m.select(c, ny, three, two);
                let xf = self.s.m.select(c, nx, one, nought);
                self.cube_major_choice(axes, zf, yf, xf)
            }
            Cube::S => {
                let (nz, nx) = (negative(self, z), negative(self, x));
                let minus_x = self.flip_float_sign(x);
                let minus_z = self.flip_float_sign(z);
                let zf = self.s.m.select(c, nz, minus_x, x);
                let xf = self.s.m.select(c, nx, z, minus_z);
                self.cube_major_choice(axes, zf, x, xf)
            }
            Cube::T => {
                let ny = negative(self, y);
                let minus_y = self.flip_float_sign(y);
                let minus_z = self.flip_float_sign(z);
                let yf = self.s.m.select(c, ny, minus_z, z);
                self.cube_major_choice(axes, minus_y, yf, minus_y)
            }
            Cube::Major => {
                let major = self.cube_major_choice(axes, z, y, x);
                let two = self.s.m.f32(TWO);
                self.s.m.bin(c, Bin::Mul, major, two)
            }
        };
        self.write_float(inst, r, guard)
    }

    fn cube_major_choice(&mut self, axes: (V, V), on_z: V, on_y: V, on_x: V) -> V {
        let c = self.cur;
        let (z_major, y_major) = axes;
        let not_z = self.s.m.select(c, y_major, on_y, on_x);
        self.s.m.select(c, z_major, on_z, not_z)
    }

    pub(super) fn lower_vector_reciprocal(
        &mut self,
        inst: &Inst,
        rounded: bool,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.float_src(inst, 0)?;
        let one = self.s.m.f32(ONE);
        let c = self.cur;
        let mut r = self.s.m.bin(c, Bin::SDiv, one, a);
        if rounded && exact::on(Piece::Rcp) && rounding_reads(self.x.p, &self.readers, inst) {
            fired("EXACT-RCP");
            r = self.rcp_rounded(a, r);
        }
        self.write_float(inst, r, guard)
    }

    pub(super) fn lower_float_unary(
        &mut self,
        inst: &Inst,
        op: OneSource,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.float_src(inst, 0)?;
        let r = match op {
            OneSource::Dx(code) => self.unary(code, a),
            OneSource::Fraction => self.fraction_below_one(a, ONE, 0x3F7F_FFFF),
            OneSource::Turns { cosine } => self.sine_of_turns(a, cosine),
        };
        self.write_float(inst, r, guard)
    }

    pub(super) fn lower_float_to_int(
        &mut self,
        inst: &Inst,
        op: ToInt,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let mut a = self.float_src(inst, 0)?;
        if let ToInt::Nearest = op {
            let half = self.s.m.f32(0x3F00_0000);
            let c = self.cur;
            a = self.s.m.bin(c, Bin::Add, a, half);
        }
        if let ToInt::Floor | ToInt::Nearest = op {
            a = self.unary(dx::ROUND_NI, a);
        }
        let cast = match op {
            ToInt::Unsigned => Cast::FpToUi,
            _ => Cast::FpToSi,
        };
        let (c, i32t) = (self.cur, self.s.t.i32);
        let r = self.s.m.cast(c, cast, a, i32t);
        self.write_int(inst, r, guard)
    }

    pub(super) fn lower_to_float(
        &mut self,
        inst: &Inst,
        from: ToFloat,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let (c, f32t) = (self.cur, self.s.t.f32);
        let f = match from {
            ToFloat::Double => {
                let (lo, hi) = self.float64_src(inst, 0)?;
                let bits = self.f64_to_f32_bits(lo, hi);
                self.as_float(bits)
            }
            ToFloat::Signed => {
                let x = self.src(inst, 0)?;
                self.s.m.cast(c, Cast::SiToFp, x, f32t)
            }
            ToFloat::Unsigned | ToFloat::Byte(_) => {
                let mut x = self.src(inst, 0)?;
                if let ToFloat::Byte(n) = from {
                    let [at, byte] = [8 * n, 0xFF].map(|k| self.s.m.i32(k));
                    let low = self.s.m.bin(c, Bin::LShr, x, at);
                    x = self.s.m.bin(c, Bin::And, low, byte);
                }
                self.s.m.cast(c, Cast::UiToFp, x, f32t)
            }
        };
        self.write_float(inst, f, guard)
    }

    pub(super) fn lower_mixed_fma(
        &mut self,
        inst: &Inst,
        v: &Valu,
        form: Mix,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let a = self.mixed_fma_term(inst, v, 0)?;
        let b = self.mixed_fma_term(inst, v, 1)?;
        let addend = self.mixed_fma_term(inst, v, 2)?;
        let mut r = self.fmad(a, b, addend);
        if form == Mix::Single {
            return self.write_float(inst, r, guard);
        }
        if v.clamp {
            r = self.unary(dx::SATURATE, r);
        }
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            return Err("a mixed-precision result");
        };
        let old = inst.read(Reg::V(reg)).and_then(|o| self.i32_of(o).ok());
        let old = old.unwrap_or_else(|| self.s.m.i32(0));
        let mut half = self.f16_narrow(r);
        let c = self.cur;
        let kept = if form == Mix::High {
            let k16 = self.s.m.i32(16);
            half = self.s.m.bin(c, Bin::Shl, half, k16);
            0xFFFF
        } else {
            0xFFFF_0000
        };
        let kept = self.s.m.i32(kept);
        let other = self.s.m.bin(c, Bin::And, old, kept);
        let x = self.s.m.bin(c, Bin::Or, other, half);
        self.write(inst, Reg::V(reg), x, guard);
        Ok(())
    }

    fn mixed_fma_term(&mut self, inst: &Inst, v: &Valu, k: usize) -> Result<V, Why> {
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        let mut x = if v.opsel_hi >> k & 1 != 0 {
            let mut h = self.half_operand(inst, op)?;
            if v.opsel >> k & 1 != 0 {
                let k16 = self.s.m.i32(16);
                let c = self.cur;
                h = self.s.m.bin(c, Bin::LShr, h, k16);
            }
            self.widen_f16(h)
        } else {
            let bits = self.operand(inst, op)?;
            self.as_float(bits)
        };
        if v.neg_hi >> k & 1 != 0 {
            x = self.unary(dx::FABS, x);
        }
        if v.neg >> k & 1 != 0 {
            x = self.flip_float_sign(x);
        }
        Ok(x)
    }

    pub(super) fn lower_pack_toward_zero(
        &mut self,
        inst: &Inst,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let low = self.float_src(inst, 0)?;
        let high = self.float_src(inst, 1)?;
        let [low, high] = [low, high].map(|f| self.f16_bits(f, true));
        let packed = self.join_halves(low, high);
        self.write_int(inst, packed, guard)
    }

    pub(super) fn lower_pack_halves(
        &mut self,
        inst: &Inst,
        v: &Valu,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let low = self.pack_b32_half(inst, v, 0)?;
        let high = self.pack_b32_half(inst, v, 1)?;
        let packed = self.join_halves(low, high);
        self.write_int(inst, packed, guard)
    }

    fn pack_b32_half(&mut self, inst: &Inst, v: &Valu, k: usize) -> Result<V, Why> {
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        let mut x = self.half_operand(inst, op)?;
        let c = self.cur;
        if v.opsel >> k & 1 != 0 {
            let k16 = self.s.m.i32(16);
            x = self.s.m.bin(c, Bin::LShr, x, k16);
        }
        let keep = self
            .s
            .m
            .i32(if v.abs >> k & 1 != 0 { 0x7FFF } else { 0xFFFF });
        x = self.s.m.bin(c, Bin::And, x, keep);
        if v.neg >> k & 1 != 0 {
            let sign = self.s.m.i32(0x8000);
            x = self.s.m.bin(c, Bin::Xor, x, sign);
        }
        Ok(x)
    }
}
