// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::values::MISSING_OPERAND;
use super::super::vector_ops::dx;
use super::super::{Lower, Why};
use super::unpacked::Integer;
use crate::emit::bitcode::{Bin, V};
use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Inst, Reg};

#[derive(Clone, Copy)]
enum PackedOp {
    Float(FloatOp),
    MultiplyAdd,
    Integer(Integer),
}

#[derive(Clone, Copy)]
enum FloatOp {
    Add,
    Mul,
    Min,
    Max,
    Fma,
}

impl PackedOp {
    fn of(rest: &str) -> Option<Self> {
        Some(match rest {
            "add_f16" => Self::Float(FloatOp::Add),
            "mul_f16" => Self::Float(FloatOp::Mul),
            "min_f16" => Self::Float(FloatOp::Min),
            "max_f16" => Self::Float(FloatOp::Max),
            "fma_f16" | "fmac_f16" => Self::Float(FloatOp::Fma),
            "mad_u16" | "mad_i16" => Self::MultiplyAdd,
            "add_u16" | "add_i16" => Self::Integer(Integer::Add),
            "sub_u16" | "sub_i16" => Self::Integer(Integer::Sub),
            "mul_lo_u16" => Self::Integer(Integer::MulLo),
            "lshlrev_b16" => Self::Integer(Integer::ShiftLeft),
            "lshrrev_b16" => Self::Integer(Integer::ShiftRight),
            "ashrrev_i16" => Self::Integer(Integer::ShiftArithmetic),
            "max_u16" => Self::Integer(Integer::Max { signed: false }),
            "min_u16" => Self::Integer(Integer::Min { signed: false }),
            "max_i16" => Self::Integer(Integer::Max { signed: true }),
            "min_i16" => Self::Integer(Integer::Min { signed: true }),
            _ => return None,
        })
    }

    fn three_sources(self) -> bool {
        matches!(self, Self::Float(FloatOp::Fma) | Self::MultiplyAdd)
    }
}

#[derive(Clone, Copy)]
struct Packed {
    op: PackedOp,
    signed: bool,
    accumulate: bool,
}

impl Packed {
    fn float(self) -> bool {
        matches!(self.op, PackedOp::Float(_))
    }
}

impl Lower<'_> {
    pub(super) fn lower_packed_halves(
        &mut self,
        inst: &Inst,
        rest: &str,
        guard: Option<V>,
    ) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a packed operation outside the vector ALU")
        };
        let accumulate = rest == "fmac_f16";
        if accumulate {
            if v.sdwa.is_some() {
                return Err("SDWA on v_pk_fmac_f16");
            }
            if v.src
                .iter()
                .take(2)
                .any(|op| matches!(op, Operand::Const(_) | Operand::Literal(_)))
            {
                return Err("a constant in v_pk_fmac_f16");
            }
        }
        let op = PackedOp::of(rest).ok_or("a packed 16-bit operation")?;
        let packed = Packed {
            op,
            signed: rest.ends_with("_i16"),
            accumulate,
        };
        if v.omod != 0 || (!packed.float() && (v.clamp || v.neg != 0 || v.neg_hi != 0)) {
            return Err("modifiers on a packed integer operation");
        }
        let low = self.packed_result(inst, v, packed, false)?;
        let high = self.packed_result(inst, v, packed, true)?;
        let r = self.join_halves(low, high);
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            return Err("a packed result outside a VGPR");
        };
        self.write(inst, Reg::V(reg), r, guard);
        Ok(())
    }

    fn packed_result(
        &mut self,
        inst: &Inst,
        v: &Valu,
        packed: Packed,
        high: bool,
    ) -> Result<V, Why> {
        let a = self.packed_source(inst, v, packed, (high, 0))?;
        let b = self.packed_source(inst, v, packed, (high, 1))?;
        let third = if packed.op.three_sources() {
            Some(self.packed_source(inst, v, packed, (high, 2))?)
        } else {
            None
        };
        let c = self.cur;
        let r = match packed.op {
            PackedOp::Float(op) => {
                let r = match op {
                    FloatOp::Add => self.s.m.bin(c, Bin::Add, a, b),
                    FloatOp::Mul => self.s.m.bin(c, Bin::Mul, a, b),
                    FloatOp::Min => self.max_min(false, a, b),
                    FloatOp::Max => self.max_min(true, a, b),
                    FloatOp::Fma => {
                        let addend = third.expect("a fused multiply-add reads source 2");
                        self.fma16(a, b, addend)
                    }
                };
                let r = if v.clamp {
                    self.unary(dx::SATURATE, r)
                } else {
                    r
                };
                self.f16_narrow(r)
            }
            PackedOp::MultiplyAdd | PackedOp::Integer(_) => {
                let k16 = self.s.m.i32(16);
                let (mut a, mut b, mut addend) = (a, b, third);
                if packed.signed {
                    a = self.extend_half_sign(a, k16);
                    b = self.extend_half_sign(b, k16);
                    addend = addend.map(|x| self.extend_half_sign(x, k16));
                }
                let k15 = self.s.m.i32(15);
                match packed.op {
                    PackedOp::Integer(op) => self.half_integer_op(op, a, b, (k16, k15)),
                    _ => {
                        let addend = addend.expect("a multiply-add reads source 2");
                        let product = self.s.m.bin(c, Bin::Mul, a, b);
                        self.s.m.bin(c, Bin::Add, product, addend)
                    }
                }
            }
        };
        let low = self.s.m.i32(0xFFFF);
        Ok(self.s.m.bin(c, Bin::And, r, low))
    }

    fn packed_source(
        &mut self,
        inst: &Inst,
        v: &Valu,
        packed: Packed,
        at: (bool, usize),
    ) -> Result<V, Why> {
        let (high, k) = at;
        let (mut x, take_high) = if packed.accumulate {
            let x = if k < 2 {
                self.src(inst, k)?
            } else {
                let held = match v.dst {
                    Some(Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)),
                    _ => None,
                };
                self.i32_of(held.ok_or("an accumulator")?)?
            };
            (x, high)
        } else {
            let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
            let select = if high { v.opsel_hi } else { v.opsel };
            let x = if packed.float() {
                self.half_operand(inst, op)?
            } else {
                self.operand(inst, op)?
            };
            (x, select >> k & 1 != 0)
        };
        let c = self.cur;
        if take_high {
            let k16 = self.s.m.i32(16);
            x = self.s.m.bin(c, Bin::LShr, x, k16);
        }
        let low = self.s.m.i32(0xFFFF);
        x = self.s.m.bin(c, Bin::And, x, low);
        if !packed.float() {
            return Ok(x);
        }
        let f = self.widen_f16(x);
        let negated = if high { v.neg_hi } else { v.neg };
        Ok(if negated >> k & 1 != 0 {
            self.flip_float_sign(f)
        } else {
            f
        })
    }
}
