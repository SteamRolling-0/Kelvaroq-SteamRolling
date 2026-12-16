// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod compare;

use super::scalar_ops::{
    BFREV, COUNTBITS, FIRSTBIT_LO, UNARY_BITS, UNARY_INT, field_mask, here, int_call, piece_on,
};
use super::{Lower, MaskData, Why, host_uses_wave32};
use crate::emit::bitcode::{Bin, Cast, Module, V, pred};
use crate::emit::exact::Piece;
use crate::emit::fired;
use crate::emit::shader::flags;
use crate::emit::wave32_lane;
use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Inst, Reg};

const A_COMPARE: Why = "a compare";
const NO_BALLOT: Why = "v_mbcnt of a mask that is no ballot (console lane layout)";

const MINUS_ONE: u8 = 193;
const IMAD: u32 = 48;
const UMAD: u32 = 49;
const ROUND_NE: u32 = 26;
const FMAX: u32 = 35;
const FMIN: u32 = 36;
const BYTE_TOP: u32 = 255.0_f32.to_bits();

const SIGN: u32 = 0x8000_0000;
const LEAST_NORMAL: u32 = 0x0080_0000;
const INFINITY: u32 = 0x7F80_0000;
const QUIET_BIT: u32 = 0x0040_0000;

const SIGNALLING_NAN: u32 = 0;
const QUIET_NAN: u32 = 1;
const POSITIVE_ZERO: u32 = 6;
const POSITIVE_DENORMAL: u32 = 7;
const POSITIVE_NORMAL: u32 = 8;
const POSITIVE_INFINITY: u32 = 9;
const MIRROR: u32 = 11;

pub(in crate::emit) const CLASS_RUNS: [(u32, u32, u32); 12] = class_runs();

const fn class_runs() -> [(u32, u32, u32); 12] {
    let positive = [
        (0, 0, POSITIVE_ZERO),
        (1, LEAST_NORMAL - 1, POSITIVE_DENORMAL),
        (LEAST_NORMAL, INFINITY - 1, POSITIVE_NORMAL),
        (INFINITY, INFINITY, POSITIVE_INFINITY),
        (INFINITY + 1, INFINITY + QUIET_BIT - 1, SIGNALLING_NAN),
        (INFINITY + QUIET_BIT, SIGN - 1, QUIET_NAN),
    ];
    let mut runs = [(0, 0, 0); 12];
    let mut k = 0;
    while k < positive.len() {
        let (first, last, class) = positive[k];
        runs[k] = (first, last, class);
        let negative = if class >= POSITIVE_ZERO {
            MIRROR - class
        } else {
            class
        };
        runs[k + positive.len()] = (first | SIGN, last | SIGN, negative);
        k += 1;
    }
    runs
}

fn low_bits(l: &mut Lower<'_>, x: V, mask: u32) -> V {
    let (m, c) = here(l);
    let k = m.i32(mask);
    m.bin(c, Bin::And, x, k)
}

fn byte_of(m: &mut Module, c: usize, x: V, rank: u32) -> V {
    let at = m.i32(8 * rank);
    let moved = m.bin(c, Bin::LShr, x, at);
    let byte = m.i32(0xFF);
    m.bin(c, Bin::And, moved, byte)
}

fn sign_byte(m: &mut Module, c: usize, x: V, raise: u32) -> V {
    let up = m.i32(raise);
    let raised = m.bin(c, Bin::Shl, x, up);
    let top = m.i32(31);
    let spread = m.bin(c, Bin::AShr, raised, top);
    let byte = m.i32(0xFF);
    m.bin(c, Bin::And, spread, byte)
}

fn permute_fixed(l: &mut Lower<'_>, a: V, b: V, selector: u32) -> V {
    let (m, c) = here(l);
    let mut word = m.i32(0);
    for rank in 0..4 {
        let code = (selector >> (8 * rank)) & 0xFF;
        let byte = match code {
            0..=3 => byte_of(m, c, b, code),
            4..=7 => byte_of(m, c, a, code - 4),
            8..=11 => {
                let from = if code < 10 { b } else { a };
                sign_byte(m, c, from, if code.is_multiple_of(2) { 16 } else { 0 })
            }
            12 => continue,
            _ => m.i32(0xFF),
        };
        let at = m.i32(8 * rank);
        let placed = m.bin(c, Bin::Shl, byte, at);
        word = m.bin(c, Bin::Or, word, placed);
    }
    word
}

fn permute_computed(l: &mut Lower<'_>, a: V, b: V, selector: V) -> V {
    let (m, c) = here(l);
    let mut word = m.i32(0);
    for rank in 0..4 {
        let code = byte_of(m, c, selector, rank);
        let four = m.i32(4);
        let zero = m.i32(0);
        let upper_bit = m.bin(c, Bin::And, code, four);
        let upper = m.cmp(c, pred::NE, upper_bit, zero);
        let source = m.select(c, upper, a, b);
        let three = m.i32(3);
        let within = m.bin(c, Bin::And, code, three);
        let at = m.bin(c, Bin::Shl, within, three);
        let moved = m.bin(c, Bin::LShr, source, at);
        let all = m.i32(0xFF);
        let mut byte = m.bin(c, Bin::And, moved, all);
        for (filled_code, from, raise) in [(8, b, 16), (9, b, 0), (10, a, 16), (11, a, 0)] {
            let filled = sign_byte(m, c, from, raise);
            let wanted = m.i32(filled_code);
            let chosen = m.cmp(c, pred::EQ, code, wanted);
            byte = m.select(c, chosen, filled, byte);
        }
        let twelve = m.i32(12);
        let cleared = m.cmp(c, pred::EQ, code, twelve);
        byte = m.select(c, cleared, zero, byte);
        let beyond = m.cmp(c, pred::IUGT, code, twelve);
        byte = m.select(c, beyond, all, byte);
        let place = m.i32(8 * rank);
        let placed = m.bin(c, Bin::Shl, byte, place);
        word = m.bin(c, Bin::Or, word, placed);
    }
    word
}

struct VectorInt<'i> {
    inst: &'i Inst,
    v: &'i Valu,
    name: &'static str,
}

impl<'i> VectorInt<'i> {
    fn of(inst: &'i Inst) -> Self {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a vector integer without vector fields")
        };
        VectorInt {
            inst,
            v,
            name: inst.name(),
        }
    }

    fn source(&self, l: &mut Lower<'_>, k: usize) -> Result<V, Why> {
        l.src(self.inst, k)
    }

    fn two(&self, l: &mut Lower<'_>) -> Result<(V, V), Why> {
        let a = self.source(l, 0)?;
        Ok((a, self.source(l, 1)?))
    }

    fn three(&self, l: &mut Lower<'_>) -> Result<(V, V, V), Why> {
        let (a, b) = self.two(l)?;
        Ok((a, b, self.source(l, 2)?))
    }

    fn lower(&self, l: &mut Lower<'_>, name: &str) -> Result<V, Why> {
        match name {
            "v_and_b32" => self.pair(l, Bin::And, false),
            "v_or_b32" => self.pair(l, Bin::Or, false),
            "v_xor_b32" => self.pair(l, Bin::Xor, false),
            "v_add_nc_u32" => self.pair(l, Bin::Add, false),
            "v_sub_nc_u32" => self.pair(l, Bin::Sub, false),
            "v_subrev_nc_u32" => self.pair(l, Bin::Sub, true),
            "v_mul_lo_u32" => self.pair(l, Bin::Mul, false),
            "v_xnor_b32" => self.inverted(l, true),
            "v_not_b32" => self.inverted(l, false),
            "v_lshlrev_b32" => self.shift(l, Bin::Shl),
            "v_lshrrev_b32" => self.shift(l, Bin::LShr),
            "v_ashrrev_i32" => self.shift(l, Bin::AShr),
            "v_lshl_add_u32" => self.chain(l, Bin::Shl, Bin::Add),
            "v_lshl_or_b32" => self.chain(l, Bin::Shl, Bin::Or),
            "v_add_lshl_u32" => self.chain(l, Bin::Add, Bin::Shl),
            "v_and_or_b32" => self.chain(l, Bin::And, Bin::Or),
            "v_or3_b32" => self.chain(l, Bin::Or, Bin::Or),
            "v_xad_u32" => self.chain(l, Bin::Xor, Bin::Add),
            "v_add3_u32" => self.chain(l, Bin::Add, Bin::Add),
            "v_xor3_b32" => self.chain(l, Bin::Xor, Bin::Xor),
            "v_mul_u32_u24" | "v_mul_i32_i24" | "v_mad_u32_u24" | "v_mad_i32_i24" => {
                self.product24(l, name)
            }
            "v_max_i32" | "v_min_i32" | "v_max_u32" | "v_min_u32" => {
                let (a, b) = self.two(l)?;
                Ok(l.int_max_min(a, b, name.ends_with("_i32"), name.starts_with("v_max")))
            }
            "v_min3_i32" | "v_max3_i32" | "v_min3_u32" | "v_max3_u32" | "v_med3_i32"
            | "v_med3_u32" => self.of_three(l, name),
            "v_mul_hi_u32" | "v_mul_hi_i32" => {
                let (a, b) = self.two(l)?;
                Ok(l.high_product(a, b, name == "v_mul_hi_i32"))
            }
            "v_bfe_u32" | "v_bfe_i32" => {
                let (a, offset, width) = self.three(l)?;
                let width = low_bits(l, width, 31);
                Ok(l.bit_field(a, offset, width, name == "v_bfe_i32"))
            }
            "v_bfi_b32" => self.field_insert(l),
            "v_bfm_b32" => {
                let (a, b) = self.two(l)?;
                let one = l.s.m.i32(1);
                let low = l.s.m.i32(31);
                Ok(field_mask(l, (a, b), one, low))
            }
            "v_alignbit_b32" | "v_alignbyte_b32" => self.align(l, name == "v_alignbyte_b32"),
            "v_bfrev_b32" => {
                let a = self.source(l, 0)?;
                Ok(int_call(l, UNARY_INT, BFREV, &[a]))
            }
            "v_bcnt_u32_b32" => {
                let (a, b) = self.two(l)?;
                let set = int_call(l, UNARY_BITS, COUNTBITS, &[a]);
                let (m, c) = here(l);
                Ok(m.bin(c, Bin::Add, set, b))
            }
            "v_ffbl_b32" => {
                let a = self.source(l, 0)?;
                Ok(int_call(l, UNARY_BITS, FIRSTBIT_LO, &[a]))
            }
            "v_perm_b32" => self.permute(l),
            "v_cvt_pk_u8_f32" => self.pack_byte(l),
            "v_mbcnt_lo_u32_b32" => self.lanes_below(l, false),
            "v_mbcnt_hi_u32_b32" => self.lanes_below(l, true),
            _ => Err(self.name),
        }
    }

    fn pair(&self, l: &mut Lower<'_>, op: Bin, reversed: bool) -> Result<V, Why> {
        let (a, b) = self.two(l)?;
        let (x, y) = if reversed { (b, a) } else { (a, b) };
        let (m, c) = here(l);
        Ok(m.bin(c, op, x, y))
    }

    fn inverted(&self, l: &mut Lower<'_>, both: bool) -> Result<V, Why> {
        let x = if both {
            let (a, b) = self.two(l)?;
            let (m, c) = here(l);
            m.bin(c, Bin::Xor, a, b)
        } else {
            self.source(l, 0)?
        };
        let (m, c) = here(l);
        let ones = m.i32(u32::MAX);
        Ok(m.bin(c, Bin::Xor, x, ones))
    }

    fn shift(&self, l: &mut Lower<'_>, op: Bin) -> Result<V, Why> {
        let (count, x) = self.two(l)?;
        let count = low_bits(l, count, 31);
        let (m, c) = here(l);
        Ok(m.bin(c, op, x, count))
    }

    fn chain(&self, l: &mut Lower<'_>, first: Bin, then: Bin) -> Result<V, Why> {
        let (a, b, d) = self.three(l)?;
        let b = if first == Bin::Shl {
            low_bits(l, b, 31)
        } else {
            b
        };
        let (m, c) = here(l);
        let t = m.bin(c, first, a, b);
        let d = if then == Bin::Shl {
            low_bits(l, d, 31)
        } else {
            d
        };
        let (m, c) = here(l);
        Ok(m.bin(c, then, t, d))
    }

    fn product24(&self, l: &mut Lower<'_>, name: &str) -> Result<V, Why> {
        let signed = name.ends_with("_i24");
        let (a, b) = self.two(l)?;
        let addend = if name.starts_with("v_mad") {
            Some(self.source(l, 2)?)
        } else {
            None
        };
        let (m, c) = here(l);
        let eight = m.i32(8);
        let down = if signed { Bin::AShr } else { Bin::LShr };
        let [a, b] = [a, b].map(|x| {
            let raised = m.bin(c, Bin::Shl, x, eight);
            m.bin(c, down, raised, eight)
        });
        let Some(addend) = addend else {
            return Ok(m.bin(c, Bin::Mul, a, b));
        };
        if piece_on(l, Piece::Ints) {
            fired("EXACT-INT");
            let opcode = if signed { IMAD } else { UMAD };
            return Ok(int_call(l, "tertiary.i32", opcode, &[a, b, addend]));
        }
        let (m, c) = here(l);
        let product = m.bin(c, Bin::Mul, a, b);
        Ok(m.bin(c, Bin::Add, product, addend))
    }

    fn of_three(&self, l: &mut Lower<'_>, name: &str) -> Result<V, Why> {
        let signed = name.ends_with("_i32");
        let (a, b, d) = self.three(l)?;
        Ok(match name.get(2..5) {
            Some("min") => {
                let t = l.int_max_min(a, b, signed, false);
                l.int_max_min(t, d, signed, false)
            }
            Some("max") => {
                let t = l.int_max_min(a, b, signed, true);
                l.int_max_min(t, d, signed, true)
            }
            _ => {
                let low = l.int_max_min(a, b, signed, false);
                let high = l.int_max_min(a, b, signed, true);
                let held = l.int_max_min(high, d, signed, false);
                l.int_max_min(low, held, signed, true)
            }
        })
    }

    fn field_insert(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let (mask, a, b) = self.three(l)?;
        let (m, c) = here(l);
        let ones = m.i32(u32::MAX);
        let outside = m.bin(c, Bin::Xor, mask, ones);
        let from_a = m.bin(c, Bin::And, mask, a);
        let from_b = m.bin(c, Bin::And, outside, b);
        Ok(m.bin(c, Bin::Or, from_a, from_b))
    }

    fn align(&self, l: &mut Lower<'_>, bytes: bool) -> Result<V, Why> {
        let (a, b, s) = self.three(l)?;
        let count = if bytes {
            let (m, c) = here(l);
            let three = m.i32(3);
            let byte = m.bin(c, Bin::And, s, three);
            m.bin(c, Bin::Shl, byte, three)
        } else {
            low_bits(l, s, 31)
        };
        let (m, c) = here(l);
        let width = m.i32(32);
        let low_part = m.bin(c, Bin::LShr, b, count);
        let left = m.bin(c, Bin::Sub, width, count);
        let low = m.i32(31);
        let left = m.bin(c, Bin::And, left, low);
        let high_part = m.bin(c, Bin::Shl, a, left);
        let zero = m.i32(0);
        let unmoved = m.cmp(c, pred::EQ, count, zero);
        let high_part = m.select(c, unmoved, zero, high_part);
        Ok(m.bin(c, Bin::Or, low_part, high_part))
    }

    fn permute(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let fixed = match self.v.src.get(2) {
            Some(&Operand::Literal(x)) => Some(x),
            Some(&Operand::Const(code)) => Some(crate::resource::inline(code).ok_or(self.name)?),
            _ => None,
        };
        let (a, b) = self.two(l)?;
        Ok(match fixed {
            Some(selector) => permute_fixed(l, a, b, selector),
            None => {
                let selector = self.source(l, 2)?;
                permute_computed(l, a, b, selector)
            }
        })
    }

    fn pack_byte(&self, l: &mut Lower<'_>) -> Result<V, Why> {
        let f = l.float_src(self.inst, 0)?;
        let rank = self.source(l, 1)?;
        let into = self.source(l, 2)?;
        let rounded = l.unary(ROUND_NE, f);
        let floor = l.s.m.f32(0);
        let ceiling = l.s.m.f32(BYTE_TOP);
        let raised = l.binary(FMAX, rounded, floor);
        let held = l.binary(FMIN, raised, ceiling);
        let i32t = l.s.t.i32;
        let (m, c) = here(l);
        let x = m.cast(c, Cast::FpToUi, held, i32t);
        let three = m.i32(3);
        let byte = m.bin(c, Bin::And, rank, three);
        let at = m.bin(c, Bin::Shl, byte, three);
        let placed = m.bin(c, Bin::Shl, x, at);
        let all = m.i32(0xFF);
        let field = m.bin(c, Bin::Shl, all, at);
        let ones = m.i32(u32::MAX);
        let around = m.bin(c, Bin::Xor, field, ones);
        let kept = m.bin(c, Bin::And, into, around);
        Ok(m.bin(c, Bin::Or, kept, placed))
    }

    fn counts_a_ballot(&self, l: &Lower<'_>) -> bool {
        let st = l.x.st;
        match self.v.src.first() {
            Some(&Operand::Const(code)) => code == MINUS_ONE,
            Some(&Operand::Scalar { code, .. }) => self
                .inst
                .read(Reg::S(code))
                .is_some_and(|w| st.masks.contains_key(&w) || st.highs.contains_key(&w)),
            _ => false,
        }
    }

    fn lanes_below(&self, l: &mut Lower<'_>, high: bool) -> Result<V, Why> {
        let (a, b) = self.two(l)?;
        match l.mask_data {
            MaskData::Host => {
                if !self.counts_a_ballot(l) {
                    return Err(NO_BALLOT);
                }
                l.s.flags |= flags::WAVE_OPS;
            }
            _ if l.s.mesh.is_none() => l.allow_cross_lane(false)?,
            _ => {}
        }
        let mut lane = l.console_lane();
        if l.guest_wave() == 32
            && l.s.mesh.is_none()
            && !host_uses_wave32()
            && l.s.m.int_value(a).is_some_and(|k| k as u32 == u32::MAX)
            && wave32_lane::on()
        {
            lane = low_bits(l, lane, 31);
        }
        let below = if high {
            let (m, c) = here(l);
            let half = m.i32(32);
            let zero = m.i32(0);
            let past = m.bin(c, Bin::Sub, lane, half);
            let in_low = m.cmp(c, pred::IULT, lane, half);
            m.select(c, in_low, zero, past)
        } else {
            lane
        };
        let (m, c) = here(l);
        let [one, full, ones, low] = [1, 32, u32::MAX, 31].map(|k| m.i32(k));
        let rank = m.bin(c, Bin::And, below, low);
        let top = m.bin(c, Bin::Shl, one, rank);
        let under = m.bin(c, Bin::Sub, top, one);
        let every = m.cmp(c, pred::IUGE, below, full);
        let mask = m.select(c, every, ones, under);
        let counted = m.bin(c, Bin::And, a, mask);
        let set = int_call(l, UNARY_BITS, COUNTBITS, &[counted]);
        let (m, c) = here(l);
        Ok(m.bin(c, Bin::Add, set, b))
    }
}

impl Lower<'_> {
    pub(super) fn lower_vector_int(&mut self, inst: &Inst, name: &str) -> Result<V, Why> {
        VectorInt::of(inst).lower(self, name)
    }

    pub(super) fn lower_compare(&mut self, inst: &Inst, rest: &str) -> Result<(), Why> {
        match compare::Compare::named(inst, rest) {
            Some(compare) => compare.lower(self),
            None => Err(A_COMPARE),
        }
    }
}
