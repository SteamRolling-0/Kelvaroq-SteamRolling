// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod packed;
mod unpacked;

use super::values::MISSING_OPERAND;
use super::vector_ops::dx;
use super::{HalfDst, Lower, Why, narrow16};
use crate::emit::bitcode::{Attr, Bin, V};
use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Program, Reg};

const HW_REG_MODE: u32 = 1;
const HALF_ROUND_LOW: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Unreached,
    Known(u8),
    Unknown,
}

impl Reach {
    fn mode(self) -> Option<u8> {
        match self {
            Self::Known(m) => Some(m),
            Self::Unreached | Self::Unknown => None,
        }
    }

    fn of(mode: Option<u8>) -> Self {
        mode.map_or(Self::Unknown, Self::Known)
    }

    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unreached, x) | (x, Self::Unreached) => x,
            (Self::Known(a), Self::Known(b)) if a == b => self,
            _ => Self::Unknown,
        }
    }
}

pub(super) fn round16(p: &Program) -> Vec<Option<u8>> {
    let mut start = vec![Reach::Unreached; p.blocks.len()];
    let Some(entry) = start.first_mut() else {
        return Vec::new();
    };
    *entry = Reach::Known(0);
    let mut queued = vec![false; p.blocks.len()];
    queued[0] = true;
    let mut work = vec![0];
    while let Some(b) = work.pop() {
        queued[b] = false;
        let block = &p.blocks[b];
        let end = block
            .insts
            .iter()
            .fold(start[b].mode(), |mode, inst| mode_after(inst, mode));
        let end = Reach::of(end);
        for next in block.exit.successors() {
            let joined = start[next].join(end);
            if joined != start[next] {
                start[next] = joined;
                if !queued[next] {
                    queued[next] = true;
                    work.push(next);
                }
            }
        }
    }
    start.into_iter().map(Reach::mode).collect()
}

pub(super) fn mode_after(inst: &Inst, mode: Option<u8>) -> Option<u8> {
    match (inst.name(), &inst.fields) {
        ("s_round_mode", &Fields::Sopp { imm }) => {
            Some((u32::from(imm) >> HALF_ROUND_LOW & 3) as u8)
        }
        (
            "s_setreg_imm32_b32" | "s_setreg_b32",
            Fields::Sop {
                src,
                imm: Some(field),
                ..
            },
        ) => {
            let field = u32::from(*field);
            let (id, low) = (field & 0x3F, field >> 6 & 0x1F);
            let end = low + (field >> 11 & 0x1F) + 1;
            if id != HW_REG_MODE || low > HALF_ROUND_LOW + 1 || end <= HALF_ROUND_LOW {
                return mode;
            }
            match src.first() {
                Some(&Operand::Literal(x))
                    if low <= HALF_ROUND_LOW && end >= HALF_ROUND_LOW + 2 =>
                {
                    Some((x >> (HALF_ROUND_LOW - low) & 3) as u8)
                }
                _ => None,
            }
        }
        _ => mode,
    }
}

impl Lower<'_> {
    pub(super) fn lower_half(
        &mut self,
        inst: &Inst,
        name: &str,
        guard: Option<V>,
    ) -> Option<Result<(), Why>> {
        let op = unpacked::HalfOp::of(name)?;
        Some(self.lower_unpacked(inst, op, guard))
    }

    pub(super) fn lower_packed(
        &mut self,
        inst: &Inst,
        rest: &str,
        guard: Option<V>,
    ) -> Result<(), Why> {
        self.lower_packed_halves(inst, rest, guard)
    }

    pub(super) fn half_bits(&mut self, inst: &Inst, k: usize) -> Result<V, Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a half source outside the vector ALU")
        };
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        let mut high = v.opsel >> k & 1 != 0;
        if let Some(sdwa) = v.sdwa {
            match sdwa.src_sel.get(k).copied().unwrap_or(6) {
                4 | 6 => {}
                5 => high = true,
                _ => return Err("a byte select on a 16-bit operation"),
            }
        }
        let mut x = match (k, self.src0) {
            (0, Some(x)) => x,
            _ => self.half_operand(inst, op)?,
        };
        let c = self.cur;
        if high {
            let k16 = self.s.m.i32(16);
            x = self.s.m.bin(c, Bin::LShr, x, k16);
        }
        let low = self.s.m.i32(0xFFFF);
        Ok(self.s.m.bin(c, Bin::And, x, low))
    }

    pub(super) fn half_float(&mut self, inst: &Inst, k: usize) -> Result<V, Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a half source outside the vector ALU")
        };
        let bits = self.half_bits(inst, k)?;
        let mut f = self.widen_f16(bits);
        if v.abs >> k & 1 != 0 {
            f = self.unary(dx::FABS, f);
        }
        if v.neg >> k & 1 != 0 {
            f = self.flip_float_sign(f);
        }
        Ok(f)
    }

    pub(super) fn widen_f16(&mut self, h: V) -> V {
        let (c, f32t) = (self.cur, self.s.t.f32);
        self.s.op(
            c,
            "legacyF16ToF32",
            Attr::ReadNone,
            f32t,
            dx::LEGACY_F16_TO_F32,
            &[h],
        )
    }

    fn extend_half_sign(&mut self, x: V, k16: V) -> V {
        let c = self.cur;
        [Bin::Shl, Bin::AShr]
            .into_iter()
            .fold(x, |y, op| self.s.m.bin(c, op, y, k16))
    }

    pub(super) fn join_halves(&mut self, low: V, high: V) -> V {
        let k16 = self.s.m.i32(16);
        let c = self.cur;
        let raised = self.s.m.bin(c, Bin::Shl, high, k16);
        self.s.m.bin(c, Bin::Or, low, raised)
    }

    fn write_half_float(&mut self, inst: &Inst, f: V, guard: Option<V>) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a 16-bit result outside the vector ALU")
        };
        let f = self.output_modifiers(v, f);
        let bits = self.f16_narrow(f);
        self.write_half(inst, bits, guard)
    }

    pub(super) fn write_half(&mut self, inst: &Inst, x: V, guard: Option<V>) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a 16-bit result outside the vector ALU")
        };
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            return Err("a 16-bit result outside a VGPR");
        };
        let dst = HalfDst::of(v)?;
        let held = inst.read(Reg::V(reg)).map(|o| self.i32_of(o));
        let old = match held {
            Some(Ok(bits)) if dst.keep => bits,
            _ => self.s.m.i32(0),
        };
        let placed = dst.place(&mut narrow16::Emit(self), x, old);
        self.write_placed(inst, Reg::V(reg), placed, guard);
        Ok(())
    }

    pub(super) fn replace_low_half(&mut self, inst: &Inst, reg: u8, x: V) -> V {
        let held = inst.read(Reg::V(reg)).and_then(|o| self.i32_of(o).ok());
        let old = held.unwrap_or_else(|| self.s.m.i32(0));
        let [high_mask, low_mask] = [0xFFFF_0000, 0xFFFF].map(|k| self.s.m.i32(k));
        let c = self.cur;
        let [kept, new] = [(old, high_mask), (x, low_mask)]
            .map(|(bits, mask)| self.s.m.bin(c, Bin::And, bits, mask));
        self.s.m.bin(c, Bin::Or, kept, new)
    }
}
