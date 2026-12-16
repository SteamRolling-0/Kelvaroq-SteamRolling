// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::scalar_ops::{here, integer_predicate, piece_on};
use super::super::{ClassPlan, Lower, Why, class_plan};
use super::{
    MIRROR, POSITIVE_DENORMAL, POSITIVE_INFINITY, POSITIVE_NORMAL, POSITIVE_ZERO, QUIET_NAN, SIGN,
    SIGNALLING_NAN,
};
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::emit::exact::Piece;
use crate::emit::fired;
use crate::gfx10::{Fields, Valu};
use crate::ir::Inst;

const INTEGER_COMPARE: Why = "an integer compare";
const WIDE_COMPARE: Why = "a 64-bit compare";

#[derive(Clone, Copy)]
struct Format {
    exponent_at: u32,
    sign_at: u32,
    exponent_max: u32,
    fraction: u32,
    quiet: u32,
}

impl Format {
    const fn of(exponent: u32, fraction: u32) -> Self {
        Format {
            exponent_at: fraction,
            sign_at: exponent + fraction,
            exponent_max: (1 << exponent) - 1,
            fraction: (1 << fraction) - 1,
            quiet: 1 << (fraction - 1),
        }
    }
}

const SINGLE: Format = Format::of(8, 23);
const HALF: Format = Format::of(5, 10);

const FLOAT_TESTS: [(&str, Option<u8>, u8); 7] = [
    ("eq", Some(pred::OEQ), pred::UNE),
    ("lt", Some(pred::OLT), pred::UGE),
    ("le", Some(pred::OLE), pred::UGT),
    ("gt", Some(pred::OGT), pred::ULE),
    ("ge", Some(pred::OGE), pred::ULT),
    ("o", Some(pred::ORD), pred::UNO),
    ("lg", None, pred::UEQ),
];

fn float_predicate(test: &str) -> Option<u8> {
    let (plain, negated) = match (test, test.strip_prefix('n')) {
        ("u", _) => ("o", true),
        (_, Some(plain)) => (plain, true),
        (_, None) => (test, false),
    };
    let &(_, own, negation) = FLOAT_TESTS.iter().find(|&&(name, ..)| name == plain)?;
    if negated { Some(negation) } else { own }
}

fn constant_answer(test: &str, always: &str) -> Option<bool> {
    match test {
        "f" => Some(false),
        _ if test == always => Some(true),
        _ => None,
    }
}

pub(super) struct Compare<'r> {
    inst: &'r Inst,
    v: &'r Valu,
    name: &'static str,
    test: &'r str,
    ty: &'r str,
}

impl<'r> Compare<'r> {
    pub(super) fn named(inst: &'r Inst, rest: &'r str) -> Option<Self> {
        let at = rest.rfind('_')?;
        let Fields::Valu(v) = &inst.fields else {
            panic!("a compare without vector fields")
        };
        Some(Compare {
            inst,
            v,
            name: inst.name(),
            test: &rest[..at],
            ty: &rest[at + 1..],
        })
    }

    pub(super) fn lower(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        match self.ty {
            "f32" | "f16" if self.test == "class" => self.class(l),
            "f32" | "f16" => self.float(l),
            "u64" | "i64" => self.wide(l),
            "u32" | "i32" | "u16" | "i16" => self.integer(l),
            _ => Err(self.name),
        }
    }

    fn float(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let answer = constant_answer(self.test, "tru");
        if answer.is_some() {
            l.constant_compare(self.inst, answer);
            return Ok(());
        }
        let (a, b) = if self.ty == "f16" {
            let a = l.half_float(self.inst, 0)?;
            (a, l.half_float(self.inst, 1)?)
        } else {
            let a = l.float_src(self.inst, 0)?;
            (a, l.float_src(self.inst, 1)?)
        };
        let (m, c) = here(l);
        let bit = if self.test == "lg" {
            let below = m.cmp(c, pred::OLT, a, b);
            let above = m.cmp(c, pred::OGT, a, b);
            m.bin(c, Bin::Or, below, above)
        } else {
            let p = float_predicate(self.test).ok_or(self.name)?;
            m.cmp(c, p, a, b)
        };
        l.record_lane_bit(self.inst, bit);
        Ok(())
    }

    fn integer(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let signed = self.ty.starts_with('i');
        let (a, b) = if self.ty.ends_with("16") {
            self.halves(l, signed)?
        } else {
            let a = l.src(self.inst, 0)?;
            (a, l.src(self.inst, 1)?)
        };
        let answer = constant_answer(self.test, "t");
        if answer.is_some() {
            l.constant_compare(self.inst, answer);
            return Ok(());
        }
        let p = integer_predicate(self.test, signed).ok_or(INTEGER_COMPARE)?;
        let (m, c) = here(l);
        let bit = m.cmp(c, p, a, b);
        l.record_lane_bit(self.inst, bit);
        Ok(())
    }

    fn halves(&self, l: &mut Lower<'_>, signed: bool) -> Result<(V, V), Why> {
        let a = l.half_bits(self.inst, 0)?;
        let b = l.half_bits(self.inst, 1)?;
        if !signed {
            return Ok((a, b));
        }
        let (m, c) = here(l);
        let half = m.i32(16);
        let [a, b] = [a, b].map(|x| {
            let raised = m.bin(c, Bin::Shl, x, half);
            m.bin(c, Bin::AShr, raised, half)
        });
        Ok((a, b))
    }

    fn wide(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let a = l.int64_src(self.inst, 0)?;
        let b = l.int64_src(self.inst, 1)?;
        let p = match self.test {
            "f" | "t" => None,
            test => integer_predicate(test, self.ty == "i64"),
        }
        .ok_or(WIDE_COMPARE)?;
        let (m, c) = here(l);
        let bit = m.cmp(c, p, a, b);
        l.record_lane_bit(self.inst, bit);
        Ok(())
    }

    fn class(&self, l: &mut Lower<'_>) -> Result<(), Why> {
        let bit = if self.ty == "f16" {
            let mut x = l.half_bits(self.inst, 0)?;
            let sign = 1 << HALF.sign_at;
            let (m, c) = here(l);
            if self.v.abs & 1 != 0 {
                let magnitude = m.i32(sign - 1);
                x = m.bin(c, Bin::And, x, magnitude);
            }
            if self.v.neg & 1 != 0 {
                let flip = m.i32(sign);
                x = m.bin(c, Bin::Xor, x, flip);
            }
            let mask = l.src(self.inst, 1)?;
            general_class(l, x, mask, HALF)
        } else {
            let f = l.float_src(self.inst, 0)?;
            let bits = l.as_int(f);
            let mask = l.src(self.inst, 1)?;
            match l.s.m.int_value(mask) {
                Some(k) if piece_on(l, Piece::Class) => {
                    fired("EXACT-CLASS");
                    planned_class(l, class_plan(k as u32), f, bits)
                }
                _ => general_class(l, bits, mask, SINGLE),
            }
        };
        l.record_lane_bit(self.inst, bit);
        Ok(())
    }
}

fn general_class(l: &mut Lower<'_>, x: V, mask: V, f: Format) -> V {
    let (m, c) = here(l);
    let exponent_at = m.i32(f.exponent_at);
    let sign_at = m.i32(f.sign_at);
    let exponent_max = m.i32(f.exponent_max);
    let fraction_field = m.i32(f.fraction);
    let quiet_bit = m.i32(f.quiet);
    let lowered = m.bin(c, Bin::LShr, x, exponent_at);
    let exponent = m.bin(c, Bin::And, lowered, exponent_max);
    let fraction = m.bin(c, Bin::And, x, fraction_field);
    let sign = m.bin(c, Bin::LShr, x, sign_at);
    let zero = m.i32(0);
    let exponent_zero = m.cmp(c, pred::EQ, exponent, zero);
    let exponent_full = m.cmp(c, pred::EQ, exponent, exponent_max);
    let fraction_zero = m.cmp(c, pred::EQ, fraction, zero);
    let quiet = m.bin(c, Bin::And, x, quiet_bit);
    let quiet = m.cmp(c, pred::NE, quiet, zero);
    let normal = m.i32(POSITIVE_NORMAL);
    let infinity = m.i32(POSITIVE_INFINITY);
    let plus_zero = m.i32(POSITIVE_ZERO);
    let denormal = m.i32(POSITIVE_DENORMAL);
    let small = m.select(c, fraction_zero, plus_zero, denormal);
    let finite = m.select(c, exponent_zero, small, normal);
    let positive = m.select(c, exponent_full, infinity, finite);
    let mirror = m.i32(MIRROR);
    let mirrored = m.bin(c, Bin::Sub, mirror, positive);
    let negative = m.cmp(c, pred::NE, sign, zero);
    let class = m.select(c, negative, mirrored, positive);
    let quiet_class = m.i32(QUIET_NAN);
    let signalling_class = m.i32(SIGNALLING_NAN);
    let nan_class = m.select(c, quiet, quiet_class, signalling_class);
    let yes = m.bool(true);
    let fraction_set = m.bin(c, Bin::Xor, fraction_zero, yes);
    let nan = m.bin(c, Bin::And, fraction_set, exponent_full);
    let class = m.select(c, nan, nan_class, class);
    let moved = m.bin(c, Bin::LShr, mask, class);
    let one = m.i32(1);
    let bit = m.bin(c, Bin::And, moved, one);
    m.cmp(c, pred::NE, bit, zero)
}

fn planned_class(l: &mut Lower<'_>, plan: ClassPlan, f: V, bits: V) -> V {
    match plan {
        ClassPlan::Constant(answer) => l.s.m.bool(answer),
        ClassPlan::Special(op, negated) => {
            let (c, i1) = (l.cur, l.s.t.i1);
            let special =
                l.s.op(c, "isSpecialFloat.f32", Attr::ReadNone, i1, op, &[f]);
            if !negated {
                return special;
            }
            let (m, c) = here(l);
            let yes = m.bool(true);
            m.bin(c, Bin::Xor, special, yes)
        }
        ClassPlan::Runs { magnitude, runs } => {
            let (m, c) = here(l);
            let (value, top) = if magnitude {
                let without_sign = m.i32(SIGN - 1);
                (m.bin(c, Bin::And, bits, without_sign), SIGN - 1)
            } else {
                (bits, u32::MAX)
            };
            let mut any: Option<V> = None;
            for (first, last) in runs {
                let within = if first == last {
                    let k = m.i32(first);
                    m.cmp(c, pred::EQ, value, k)
                } else if first == 0 {
                    let k = m.i32(last);
                    m.cmp(c, pred::IULE, value, k)
                } else if last == top {
                    let k = m.i32(first);
                    m.cmp(c, pred::IUGE, value, k)
                } else {
                    let k = m.i32(first);
                    let distance = m.bin(c, Bin::Sub, value, k);
                    let span = m.i32(last.wrapping_sub(first));
                    m.cmp(c, pred::IULE, distance, span)
                };
                any = Some(match any {
                    Some(so_far) => m.bin(c, Bin::Or, so_far, within),
                    None => within,
                });
            }
            any.unwrap_or_else(|| m.bool(false))
        }
    }
}
