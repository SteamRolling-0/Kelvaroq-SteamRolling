// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::values::{MISSING_OPERAND, UNREAD_OPERAND};
use super::{LANE_MASK, Lower, Val, Why};
use crate::emit::bitcode::{Attr, Bin, Cast, Module, V, pred};
use crate::emit::exact::{self, Piece};
use crate::emit::fired;
use crate::emit::shader::flags;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{EXEC, Inst, Reg};

const UNMODELLED: Why = "a register the emitter does not model";
const SIGNED_CARRY: Why = "the carry of a scalar operation";
const UNREAD_SCC: Why = "an unread SCC";
const SCC_WITHOUT_BIT: Why = "SCC without a value";
const SPECIAL_HIGH: Why = "a special operand";
const WIDE_SCALAR_COMPARE: Why = "a 64-bit scalar compare";
const SCALAR_COMPARE: Why = "a scalar compare";

const UNMODELLED_NAMES: [&str; 4] = [
    "s_setreg_imm32_b32",
    "s_setreg_b32",
    "s_swappc_b64",
    "s_version",
];
const WIDE_ENDS: [&str; 3] = ["_b64", "_u64", "_i64"];
const SCC_UNMADE: [&str; 6] = [
    "s_mov_b32",
    "s_movk_i32",
    "s_cselect_b32",
    "s_brev_b32",
    "s_mul_i32",
    "s_mulk_i32",
];

pub(super) const UNARY_BITS: &str = "unaryBits.i32";
pub(super) const UNARY_INT: &str = "unary.i32";
pub(super) const BFREV: u32 = 30;
pub(super) const COUNTBITS: u32 = 31;
pub(super) const FIRSTBIT_LO: u32 = 32;
const FIRSTBIT_HI: u32 = 33;
const FIRSTBIT_SHI: u32 = 34;
const IMAX: u32 = 37;
const IMIN: u32 = 38;
const UMAX: u32 = 39;
const UMIN: u32 = 40;
const IMUL: u32 = 41;
const UMUL: u32 = 42;

#[derive(Default)]
pub(super) struct IntegerState {
    ints: Option<bool>,
    class: Option<bool>,
}

pub(super) fn piece_on(l: &mut Lower<'_>, piece: Piece) -> bool {
    let kept = match piece {
        Piece::Ints => &mut l.integer_state.ints,
        Piece::Class => &mut l.integer_state.class,
        _ => return exact::on(piece),
    };
    *kept.get_or_insert_with(|| exact::on(piece))
}

pub(super) fn here<'m>(l: &'m mut Lower<'_>) -> (&'m mut Module, usize) {
    (&mut l.s.m, l.cur)
}

pub(super) fn int_call(l: &mut Lower<'_>, class: &str, opcode: u32, args: &[V]) -> V {
    let (c, ty) = (l.cur, l.s.t.i32);
    l.s.op(c, class, Attr::ReadNone, ty, opcode, args)
}

pub(super) fn integer_predicate(test: &str, signed: bool) -> Option<u8> {
    let (if_signed, if_unsigned) = match test {
        "eq" => return Some(pred::EQ),
        "lg" | "ne" => return Some(pred::NE),
        "gt" => (pred::SGT, pred::IUGT),
        "ge" => (pred::SGE, pred::IUGE),
        "lt" => (pred::SLT, pred::IULT),
        "le" => (pred::SLE, pred::IULE),
        _ => return None,
    };
    Some(if signed { if_signed } else { if_unsigned })
}

fn extreme(signed: bool, max: bool) -> (u8, u32) {
    match (signed, max) {
        (true, true) => (pred::SGT, IMAX),
        (true, false) => (pred::SLT, IMIN),
        (false, true) => (pred::IUGT, UMAX),
        (false, false) => (pred::IULT, UMIN),
    }
}

pub(super) fn field_mask(l: &mut Lower<'_>, (width, offset): (V, V), one: V, low: V) -> V {
    let (m, c) = here(l);
    let width = m.bin(c, Bin::And, width, low);
    let offset = m.bin(c, Bin::And, offset, low);
    let top = m.bin(c, Bin::Shl, one, width);
    let ones = m.bin(c, Bin::Sub, top, one);
    m.bin(c, Bin::Shl, ones, offset)
}

#[derive(Clone, Copy)]
struct Logic {
    op: Option<Bin>,
    invert_second: bool,
    invert_result: bool,
}

impl Logic {
    fn named(word: &str) -> Option<Self> {
        let (op, invert_second, invert_result) = match word {
            "and" => (Some(Bin::And), false, false),
            "or" => (Some(Bin::Or), false, false),
            "xor" => (Some(Bin::Xor), false, false),
            "andn2" => (Some(Bin::And), true, false),
            "orn2" => (Some(Bin::Or), true, false),
            "nand" => (Some(Bin::And), false, true),
            "nor" => (Some(Bin::Or), false, true),
            "xnor" => (Some(Bin::Xor), false, true),
            "not" => (None, false, true),
            _ => return None,
        };
        Some(Logic {
            op,
            invert_second,
            invert_result,
        })
    }

    fn apply(self, l: &mut Lower<'_>, a: V, b: Option<V>, ones: V) -> V {
        let (m, c) = here(l);
        let mut x = a;
        if let (Some(op), Some(mut y)) = (self.op, b) {
            if self.invert_second {
                y = m.bin(c, Bin::Xor, y, ones);
            }
            x = m.bin(c, op, x, y);
        }
        if self.invert_result {
            x = m.bin(c, Bin::Xor, x, ones);
        }
        x
    }
}

struct Scalar<'i> {
    inst: &'i Inst,
    name: &'static str,
    dst: Option<Operand>,
    src: &'i [Operand],
    imm: u16,
}

impl<'i> Scalar<'i> {
    fn of(inst: &'i Inst) -> Self {
        let Fields::Sop { dst, src, imm } = &inst.fields else {
            panic!("a scalar ALU instruction without scalar fields")
        };
        Scalar {
            inst,
            name: inst.name(),
            dst: *dst,
            src,
            imm: imm.unwrap_or(0),
        }
    }

    fn writes_mask(&self, l: &Lower<'_>) -> bool {
        let low = match self.dst {
            Some(Operand::Scalar { code, .. }) => self.inst.write(Reg::S(code)),
            _ => None,
        };
        self.inst.write(Reg::S(EXEC)).is_some() || l.is_low_mask(low)
    }

    fn read(&self, l: &mut Lower<'_>, op: Option<&Operand>) -> Result<V, Why> {
        l.operand(self.inst, op.ok_or(MISSING_OPERAND)?)
    }

    fn source(&self, l: &mut Lower<'_>, k: usize) -> Result<V, Why> {
        self.read(l, self.src.get(k))
    }

    fn sources(&self, l: &mut Lower<'_>) -> Result<(V, V), Why> {
        let a = self.source(l, 0)?;
        Ok((a, self.source(l, 1)?))
    }

    fn destination(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        self.read(l, self.dst.as_ref())
    }

    fn wide_source(&self, l: &mut Lower<'_>, k: usize, high: bool) -> Result<V, Why> {
        let Some(&op) = self.src.get(k) else {
            return Ok(l.s.m.i32(0));
        };
        if !high {
            return l.operand(self.inst, &op);
        }
        let upper = match op {
            Operand::Scalar { code, .. } if code != NULL => {
                let next = self.inst.read(Reg::S(code.wrapping_add(1)));
                return l.i32_of(next.ok_or(UNREAD_OPERAND)?);
            }
            Operand::Const(code) => {
                let low = crate::resource::inline(code).ok_or(SPECIAL_HIGH)?;
                if (low as i32) < 0 { u32::MAX } else { 0 }
            }
            _ => 0,
        };
        Ok(l.s.m.i32(upper))
    }

    fn immediate(&self, l: &mut Lower<'_>, signed: bool) -> V {
        let x = if signed {
            i32::from(self.imm as i16) as u32
        } else {
            u32::from(self.imm)
        };
        l.s.m.i32(x)
    }

    fn put(&self, l: &mut Lower<'_>, high: bool, val: Val) {
        if let Some(Operand::Scalar { code, .. }) = self.dst {
            let reg = if high { code.wrapping_add(1) } else { code };
            l.record(self.inst, Reg::S(reg), val);
        }
    }

    fn put_scc(&self, l: &mut Lower<'_>, val: Val) {
        l.record(self.inst, Reg::Scc, val);
    }

    fn program_counter(&self, l: &mut Lower<'_>) {
        let high = l.s.m.i32(0);
        let next = l.s.m.i32((self.inst.machine.offset + 4) as u32);
        self.put(l, false, Val::I32(next));
        self.put(l, true, Val::I32(high));
    }

    fn bit_test(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let index = self.source(l, 1)?;
        let (m, c) = here(l);
        let low = m.i32(31);
        let rank = m.bin(c, Bin::And, index, low);
        let word = if self.name.ends_with("_b64") {
            let lo = self.wide_source(l, 0, false)?;
            let hi = self.wide_source(l, 0, true)?;
            let (m, c) = here(l);
            let upper = m.i32(32);
            let half = m.bin(c, Bin::And, index, upper);
            let zero = m.i32(0);
            let in_high = m.cmp(c, pred::NE, half, zero);
            m.select(c, in_high, hi, lo)
        } else {
            self.source(l, 0)?
        };
        let (m, c) = here(l);
        let moved = m.bin(c, Bin::LShr, word, rank);
        let one = m.i32(1);
        let bit = m.bin(c, Bin::And, moved, one);
        let wanted = m.i32(u32::from(self.name.starts_with("s_bitcmp1")));
        let scc = m.cmp(c, pred::EQ, bit, wanted);
        self.put_scc(l, Val::Bit(scc));
        Ok(())
    }

    fn dwords_equal(&self, l: &mut Lower<'_>, high: bool) -> Result<V, Why> {
        let a = self.wide_source(l, 0, high)?;
        let b = self.wide_source(l, 1, high)?;
        let (m, c) = here(l);
        Ok(m.cmp(c, pred::EQ, a, b))
    }

    fn equal_wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let low = self.dwords_equal(l, false)?;
        let high = self.dwords_equal(l, true)?;
        let (m, c) = here(l);
        let mut scc = m.bin(c, Bin::And, low, high);
        if self.name == "s_cmp_lg_u64" {
            let yes = m.bool(true);
            scc = m.bin(c, Bin::Xor, scc, yes);
        }
        self.put_scc(l, Val::Bit(scc));
        Ok(())
    }

    fn compare(&self, l: &mut Lower<'_>, rest: &str, immediate: bool) -> Result<(), Why> {
        let signed = self.name.ends_with("_i32");
        let (a, b) = if immediate {
            let b = self.immediate(l, signed);
            (self.source(l, 0)?, b)
        } else if rest.ends_with("64") {
            return Err(WIDE_SCALAR_COMPARE);
        } else {
            self.sources(l)?
        };
        let p = rest
            .get(..2)
            .and_then(|test| integer_predicate(test, signed))
            .ok_or(SCALAR_COMPARE)?;
        let (m, c) = here(l);
        let scc = m.cmp(c, p, a, b);
        self.put_scc(l, Val::Bit(scc));
        Ok(())
    }

    fn wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        match self.name {
            "s_bcnt0_i32_b64" | "s_bcnt1_i32_b64" => self.count_wide(l),
            "s_ff1_i32_b64" => self.first_set_wide(l),
            "s_lshl_b64" | "s_lshr_b64" | "s_ashr_i64" => self.shift_wide(l),
            "s_mov_b64" => {
                self.copy_wide(l);
                Ok(())
            }
            "s_cselect_b64" => self.choose_wide(l),
            name => {
                let logic = name
                    .strip_prefix("s_")
                    .and_then(|word| word.strip_suffix("_b64"))
                    .and_then(Logic::named)
                    .ok_or(name)?;
                self.logic_wide(l, logic)
            }
        }
    }

    fn count_wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let lo = self.wide_source(l, 0, false)?;
        let hi = self.wide_source(l, 0, true)?;
        let low_count = int_call(l, UNARY_BITS, COUNTBITS, &[lo]);
        let high_count = int_call(l, UNARY_BITS, COUNTBITS, &[hi]);
        let (m, c) = here(l);
        let mut count = m.bin(c, Bin::Add, low_count, high_count);
        if self.name == "s_bcnt0_i32_b64" {
            let width = m.i32(64);
            count = m.bin(c, Bin::Sub, width, count);
        }
        let zero = m.i32(0);
        let any = m.cmp(c, pred::NE, count, zero);
        self.put(l, false, Val::I32(count));
        self.put_scc(l, Val::Bit(any));
        Ok(())
    }

    fn first_set_wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let lo = self.wide_source(l, 0, false)?;
        let hi = self.wide_source(l, 0, true)?;
        let in_low = int_call(l, UNARY_BITS, FIRSTBIT_LO, &[lo]);
        let in_high = int_call(l, UNARY_BITS, FIRSTBIT_LO, &[hi]);
        let (m, c) = here(l);
        let zero = m.i32(0);
        let half = m.i32(32);
        let above = m.bin(c, Bin::Add, in_high, half);
        let high_clear = m.cmp(c, pred::EQ, hi, zero);
        let upper = m.select(c, high_clear, in_high, above);
        let low_set = m.cmp(c, pred::NE, lo, zero);
        let rank = m.select(c, low_set, in_low, upper);
        self.put(l, false, Val::I32(rank));
        Ok(())
    }

    fn logic_wide(&self, l: &mut Lower<'_>, logic: Logic) -> Result<(), Why> {
        let ones = l.s.m.i32(u32::MAX);
        let lo = self.logic_dword(l, logic, false, ones)?;
        let hi = self.logic_dword(l, logic, true, ones)?;
        let (m, c) = here(l);
        let either = m.bin(c, Bin::Or, lo, hi);
        let zero = m.i32(0);
        let any = m.cmp(c, pred::NE, either, zero);
        self.put(l, false, Val::I32(lo));
        self.put(l, true, Val::I32(hi));
        self.put_scc(l, Val::Bit(any));
        Ok(())
    }

    fn logic_dword(&self, l: &mut Lower<'_>, logic: Logic, high: bool, ones: V) -> Result<V, Why> {
        let a = self.wide_source(l, 0, high)?;
        let b = if logic.op.is_some() {
            Some(self.wide_source(l, 1, high)?)
        } else {
            None
        };
        Ok(logic.apply(l, a, b, ones))
    }

    fn shift_wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let lo = self.wide_source(l, 0, false)?;
        let hi = self.wide_source(l, 0, true)?;
        let count = self.source(l, 1)?;
        l.s.flags |= flags::INT64;
        let joined = l.join64(lo, hi);
        let wide = l.s.m.int(64);
        let op = match self.name {
            "s_lshl_b64" => Bin::Shl,
            "s_lshr_b64" => Bin::LShr,
            _ => Bin::AShr,
        };
        let (m, c) = here(l);
        let low = m.i32(63);
        let by = m.bin(c, Bin::And, count, low);
        let by = m.cast(c, Cast::ZExt, by, wide);
        let shifted = m.bin(c, op, joined, by);
        let (r0, r1) = l.split64(shifted);
        let (m, c) = here(l);
        let either = m.bin(c, Bin::Or, r0, r1);
        let zero = m.i32(0);
        let any = m.cmp(c, pred::NE, either, zero);
        self.put(l, false, Val::I32(r0));
        self.put(l, true, Val::I32(r1));
        self.put_scc(l, Val::Bit(any));
        Ok(())
    }

    fn copy_wide(&self, l: &mut Lower<'_>) {
        for high in [false, true] {
            let dword = self.wide_source(l, 0, high);
            self.put(l, high, dword.map_or_else(Val::Missing, Val::I32));
        }
    }

    fn choose_wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let scc = l.read_scc(self.inst)?;
        for high in [false, true] {
            let a = self.wide_source(l, 0, high)?;
            let b = self.wide_source(l, 1, high)?;
            let (m, c) = here(l);
            let x = m.select(c, scc, a, b);
            self.put(l, high, Val::I32(x));
        }
        Ok(())
    }

    fn narrow(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let (result, carry) = self.narrow_result(l)?;
        self.put(l, false, Val::I32(result));
        if self.inst.write(Reg::Scc).is_none() {
            return Ok(());
        }
        let scc = match carry {
            Some(carry) => Val::Bit(carry),
            None if SCC_UNMADE.contains(&self.name) => return Ok(()),
            None if self.name.starts_with("s_add") || self.name.starts_with("s_sub") => {
                Val::Missing(SIGNED_CARRY)
            }
            None => {
                let (m, c) = here(l);
                let zero = m.i32(0);
                Val::Bit(m.cmp(c, pred::NE, result, zero))
            }
        };
        self.put_scc(l, scc);
        Ok(())
    }

    fn narrow_result(&self, l: &mut Lower<'_>) -> Result<(V, Option<V>), Why> {
        let alone = |x: V| (x, None);
        Ok(match self.name {
            "s_mov_b32" => alone(self.source(l, 0)?),
            "s_movk_i32" => alone(self.immediate(l, true)),
            "s_cselect_b32" => alone(self.choose(l)?),
            "s_sext_i32_i8" => alone(self.sign_extend(l, 8)?),
            "s_sext_i32_i16" => alone(self.sign_extend(l, 16)?),
            "s_brev_b32" => alone(self.scan(l, UNARY_INT, BFREV)?),
            "s_flbit_i32_b32" => alone(self.scan(l, UNARY_BITS, FIRSTBIT_HI)?),
            "s_flbit_i32" => alone(self.scan(l, UNARY_BITS, FIRSTBIT_SHI)?),
            "s_ff1_i32_b32" => alone(self.scan(l, UNARY_BITS, FIRSTBIT_LO)?),
            "s_bcnt1_i32_b32" => alone(self.scan(l, UNARY_BITS, COUNTBITS)?),
            "s_bcnt0_i32_b32" => alone(self.clear_bits(l)?),
            "s_add_u32" | "s_add_i32" | "s_addk_i32" | "s_sub_u32" | "s_sub_i32" | "s_mul_i32"
            | "s_mulk_i32" => self.arithmetic(l)?,
            "s_addc_u32" | "s_subb_u32" => self.carried(l)?,
            "s_mul_hi_u32" | "s_mul_hi_i32" => {
                let (a, b) = self.sources(l)?;
                alone(l.high_product(a, b, self.name == "s_mul_hi_i32"))
            }
            "s_bfe_u32" | "s_bfe_i32" => alone(self.field(l)?),
            "s_lshl_b32" | "s_lshr_b32" | "s_ashr_i32" => alone(self.shift(l)?),
            "s_lshl1_add_u32" => self.shift_add(l, 1)?,
            "s_lshl2_add_u32" => self.shift_add(l, 2)?,
            "s_lshl3_add_u32" => self.shift_add(l, 3)?,
            "s_lshl4_add_u32" => self.shift_add(l, 4)?,
            "s_min_u32" | "s_max_u32" | "s_min_i32" | "s_max_i32" => self.min_max(l)?,
            "s_abs_i32" => alone(self.absolute(l)?),
            "s_bitset0_b32" | "s_bitset1_b32" => alone(self.bit_set(l)?),
            "s_bfm_b32" => {
                let (a, b) = self.sources(l)?;
                let low = l.s.m.i32(31);
                let one = l.s.m.i32(1);
                alone(field_mask(l, (a, b), one, low))
            }
            name => {
                let logic = name
                    .strip_prefix("s_")
                    .and_then(|word| word.strip_suffix("_b32"))
                    .and_then(Logic::named)
                    .ok_or(name)?;
                let a = self.source(l, 0)?;
                let b = if logic.op.is_some() {
                    Some(self.source(l, 1)?)
                } else {
                    None
                };
                let ones = l.s.m.i32(u32::MAX);
                alone(logic.apply(l, a, b, ones))
            }
        })
    }

    fn choose(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let scc = l.read_scc(self.inst)?;
        let (a, b) = self.sources(l)?;
        let (m, c) = here(l);
        Ok(m.select(c, scc, a, b))
    }

    fn sign_extend(&self, l: &mut Lower<'_>, bits: u32) -> Result<V, Why> {
        let a = self.source(l, 0)?;
        let (m, c) = here(l);
        let above = m.i32(32 - bits);
        let raised = m.bin(c, Bin::Shl, a, above);
        Ok(m.bin(c, Bin::AShr, raised, above))
    }

    fn scan(&self, l: &mut Lower<'_>, class: &str, opcode: u32) -> Result<V, Why> {
        let a = self.source(l, 0)?;
        Ok(int_call(l, class, opcode, &[a]))
    }

    fn clear_bits(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let set = self.scan(l, UNARY_BITS, COUNTBITS)?;
        let (m, c) = here(l);
        let width = m.i32(32);
        Ok(m.bin(c, Bin::Sub, width, set))
    }

    fn arithmetic(&self, l: &mut Lower<'_>) -> Result<(V, Option<V>), Why> {
        let (a, b) = if self.name.ends_with("k_i32") {
            let a = self.destination(l)?;
            (a, self.immediate(l, true))
        } else {
            self.sources(l)?
        };
        let subtract = self.name.starts_with("s_sub");
        if self.name.ends_with("_u32") {
            let c = l.cur;
            let (sum, carry) = l.add_with_carry(c, subtract, a, b, None);
            return Ok((sum, Some(carry)));
        }
        let op = if self.name.starts_with("s_mul") {
            Bin::Mul
        } else if subtract {
            Bin::Sub
        } else {
            Bin::Add
        };
        let (m, c) = here(l);
        Ok((m.bin(c, op, a, b), None))
    }

    fn carried(&self, l: &mut Lower<'_>) -> Result<(V, Option<V>), Why> {
        let (a, b) = self.sources(l)?;
        let carry_in = l.read_scc(self.inst)?;
        let c = l.cur;
        let (sum, carry) = l.add_with_carry(c, self.name == "s_subb_u32", a, b, Some(carry_in));
        Ok((sum, Some(carry)))
    }

    fn field(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let (a, b) = self.sources(l)?;
        let (m, c) = here(l);
        let at = m.i32(16);
        let seven = m.i32(127);
        let width = m.bin(c, Bin::LShr, b, at);
        let width = m.bin(c, Bin::And, width, seven);
        Ok(l.bit_field(a, b, width, self.name == "s_bfe_i32"))
    }

    fn shift(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let (a, b) = self.sources(l)?;
        let op = match self.name {
            "s_lshl_b32" => Bin::Shl,
            "s_lshr_b32" => Bin::LShr,
            _ => Bin::AShr,
        };
        let (m, c) = here(l);
        let low = m.i32(31);
        let by = m.bin(c, Bin::And, b, low);
        Ok(m.bin(c, op, a, by))
    }

    fn shift_add(&self, l: &mut Lower<'_>, n: u32) -> Result<(V, Option<V>), Why> {
        let (a, b) = self.sources(l)?;
        let (m, c) = here(l);
        let by = m.i32(n);
        let shifted = m.bin(c, Bin::Shl, a, by);
        let sum = m.bin(c, Bin::Add, shifted, b);
        let back = m.i32(32 - n);
        let lost = m.bin(c, Bin::LShr, a, back);
        let zero = m.i32(0);
        let shift_lost = m.cmp(c, pred::NE, lost, zero);
        let sum_wrapped = m.cmp(c, pred::IULT, sum, shifted);
        let carry = m.bin(c, Bin::Or, shift_lost, sum_wrapped);
        Ok((sum, Some(carry)))
    }

    fn min_max(&self, l: &mut Lower<'_>) -> Result<(V, Option<V>), Why> {
        let (a, b) = self.sources(l)?;
        let (first, opcode) = extreme(self.name.ends_with("_i32"), self.name.starts_with("s_max"));
        let (m, c) = here(l);
        let first_kept = m.cmp(c, first, a, b);
        let kept = if piece_on(l, Piece::Ints) {
            fired("EXACT-INT");
            int_call(l, "binary.i32", opcode, &[a, b])
        } else {
            let (m, c) = here(l);
            m.select(c, first_kept, a, b)
        };
        Ok((kept, Some(first_kept)))
    }

    fn absolute(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let a = self.source(l, 0)?;
        let (m, c) = here(l);
        let zero = m.i32(0);
        let negative = m.cmp(c, pred::SLT, a, zero);
        let negated = m.bin(c, Bin::Sub, zero, a);
        Ok(m.select(c, negative, negated, a))
    }

    fn bit_set(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let old = self.destination(l)?;
        let a = self.source(l, 0)?;
        let (m, c) = here(l);
        let low = m.i32(31);
        let one = m.i32(1);
        let rank = m.bin(c, Bin::And, a, low);
        let bit = m.bin(c, Bin::Shl, one, rank);
        if self.name == "s_bitset1_b32" {
            return Ok(m.bin(c, Bin::Or, old, bit));
        }
        let ones = m.i32(u32::MAX);
        let others = m.bin(c, Bin::Xor, bit, ones);
        Ok(m.bin(c, Bin::And, old, others))
    }
}

impl Lower<'_> {
    pub(super) fn lower_salu(&mut self, inst: &Inst) -> Result<(), Why> {
        let op = Scalar::of(inst);
        if op.writes_mask(self) {
            return Err(LANE_MASK);
        }
        let name = op.name;
        if UNMODELLED_NAMES.contains(&name) || name.starts_with("s_waitcnt") {
            return Err(UNMODELLED);
        }
        if name == "s_getpc_b64" {
            op.program_counter(self);
            Ok(())
        } else if name.starts_with("s_bitcmp") {
            op.bit_test(self)
        } else if let Some(rest) = name.strip_prefix("s_cmp_") {
            if rest.ends_with("_u64") {
                op.equal_wide(self)
            } else {
                op.compare(self, rest, false)
            }
        } else if let Some(rest) = name.strip_prefix("s_cmpk_") {
            op.compare(self, rest, true)
        } else if WIDE_ENDS.iter().any(|end| name.ends_with(end)) {
            op.wide(self)
        } else {
            op.narrow(self)
        }
    }

    pub(super) fn add_with_carry(
        &mut self,
        block: usize,
        subtract: bool,
        a: V,
        b: V,
        carry_in: Option<V>,
    ) -> (V, V) {
        let i32t = self.s.t.i32;
        let m = &mut self.s.m;
        let op = if subtract { Bin::Sub } else { Bin::Add };
        let first = m.bin(block, op, a, b);
        let carry = if subtract {
            m.cmp(block, pred::IULT, a, b)
        } else {
            m.cmp(block, pred::IULT, first, a)
        };
        let Some(carry_in) = carry_in else {
            return (first, carry);
        };
        let one = m.cast(block, Cast::ZExt, carry_in, i32t);
        let result = m.bin(block, op, first, one);
        let edge = m.i32(if subtract { 0 } else { u32::MAX });
        let at_edge = m.cmp(block, pred::EQ, first, edge);
        let again = m.bin(block, Bin::And, carry_in, at_edge);
        (result, m.bin(block, Bin::Or, carry, again))
    }

    pub(super) fn read_scc(&mut self, inst: &Inst) -> Result<V, Why> {
        let Some(read) = inst.read(Reg::Scc) else {
            return Err(UNREAD_SCC);
        };
        if let Val::Bit(bit) = self.get(read)? {
            Ok(bit)
        } else {
            Err(SCC_WITHOUT_BIT)
        }
    }

    pub(super) fn bit_field(&mut self, a: V, offset: V, width: V, signed: bool) -> V {
        let (m, c) = here(self);
        let [low, full_width, zero, one, ones] = [31, 32, 0, 1, u32::MAX].map(|k| m.i32(k));
        let at = m.bin(c, Bin::And, offset, low);
        let moved = m.bin(c, if signed { Bin::AShr } else { Bin::LShr }, a, at);
        let whole = m.cmp(c, pred::IUGE, width, full_width);
        let bits = m.bin(c, Bin::And, width, low);
        let top = m.bin(c, Bin::Shl, one, bits);
        let below = m.bin(c, Bin::Sub, top, one);
        let mask = m.select(c, whole, ones, below);
        let field = m.bin(c, Bin::And, moved, mask);
        if !signed {
            return field;
        }
        let spare = m.bin(c, Bin::Sub, full_width, bits);
        let spare = m.bin(c, Bin::And, spare, low);
        let raised = m.bin(c, Bin::Shl, field, spare);
        let extended = m.bin(c, Bin::AShr, raised, spare);
        let empty = m.cmp(c, pred::EQ, bits, zero);
        let as_is = m.bin(c, Bin::Or, whole, empty);
        m.select(c, as_is, field, extended)
    }

    pub(super) fn high_product(&mut self, a: V, b: V, signed: bool) -> V {
        if piece_on(self, Piece::Ints) {
            fired("EXACT-INT");
            let i32t = self.s.t.i32;
            let both = self.s.m.named_struct("dx.types.twoi32", vec![i32t, i32t]);
            let c = self.cur;
            let opcode = if signed { IMUL } else { UMUL };
            let product = self.s.op(
                c,
                "binaryWithTwoOuts.i32",
                Attr::ReadNone,
                both,
                opcode,
                &[a, b],
            );
            return self.s.m.extract(c, product, 0);
        }
        let (i32t, c) = (self.s.t.i32, self.cur);
        let m = &mut self.s.m;
        let wide = m.int(64);
        let widen = if signed { Cast::SExt } else { Cast::ZExt };
        let a = m.cast(c, widen, a, wide);
        let b = m.cast(c, widen, b, wide);
        let product = m.bin(c, Bin::Mul, a, b);
        let half = m.int_const(wide, 32);
        let high = m.bin(c, Bin::LShr, product, half);
        self.s.flags |= flags::INT64;
        self.s.m.cast(c, Cast::Trunc, high, i32t)
    }

    pub(super) fn int_max_min(&mut self, a: V, b: V, signed: bool, max: bool) -> V {
        let (first, opcode) = extreme(signed, max);
        if piece_on(self, Piece::Ints) {
            fired("EXACT-INT");
            return int_call(self, "binary.i32", opcode, &[a, b]);
        }
        let (m, c) = here(self);
        let first_kept = m.cmp(c, first, a, b);
        m.select(c, first_kept, a, b)
    }
}
