// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::bitcode::{Bin, V, pred};
use super::narrow16::Emit;

pub(super) trait Fops {
    type V: Copy;
    fn k(&mut self, x: u32) -> Self::V;
    fn kf(&mut self, bits: u32) -> Self::V;
    fn int(&mut self, op: Bin, a: Self::V, b: Self::V) -> Self::V;
    fn float(&mut self, op: Bin, a: Self::V, b: Self::V) -> Self::V;
    fn cmp(&mut self, p: u8, a: Self::V, b: Self::V) -> Self::V;
    fn select(&mut self, c: Self::V, a: Self::V, b: Self::V) -> Self::V;
    fn bits(&mut self, f: Self::V) -> Self::V;
    fn as_float(&mut self, x: Self::V) -> Self::V;
    fn max_min(&mut self, max: bool, a: Self::V, b: Self::V) -> Self::V;
}

impl Fops for Emit<'_, '_> {
    type V = V;

    fn k(&mut self, x: u32) -> V {
        self.0.s.m.i32(x)
    }

    fn kf(&mut self, bits: u32) -> V {
        self.0.s.m.f32(bits)
    }

    fn int(&mut self, op: Bin, a: V, b: V) -> V {
        let c = self.0.cur;
        self.0.s.m.bin(c, op, a, b)
    }

    fn float(&mut self, op: Bin, a: V, b: V) -> V {
        let c = self.0.cur;
        self.0.s.m.bin(c, op, a, b)
    }

    fn cmp(&mut self, p: u8, a: V, b: V) -> V {
        let c = self.0.cur;
        self.0.s.m.cmp(c, p, a, b)
    }

    fn select(&mut self, cond: V, a: V, b: V) -> V {
        let c = self.0.cur;
        self.0.s.m.select(c, cond, a, b)
    }

    fn bits(&mut self, f: V) -> V {
        self.0.as_int(f)
    }

    fn as_float(&mut self, x: V) -> V {
        self.0.as_float(x)
    }

    fn max_min(&mut self, max: bool, a: V, b: V) -> V {
        self.0.binary(if max { 35 } else { 36 }, a, b)
    }
}

pub(super) fn fma16<E: Fops>(e: &mut E, a: E::V, b: E::V, c: E::V) -> E::V {
    let p = e.float(Bin::Mul, a, b);
    let s = e.float(Bin::Add, p, c);
    let bv = e.float(Bin::Sub, s, p);
    let av = e.float(Bin::Sub, s, bv);
    let ea = e.float(Bin::Sub, p, av);
    let eb = e.float(Bin::Sub, c, bv);
    let err = e.float(Bin::Add, ea, eb);
    let (sb, errb) = (e.bits(s), e.bits(err));
    let (magnitude, one) = (e.k(0x7FFF_FFFF), e.k(1));
    let m = e.int(Bin::And, errb, magnitude);
    let m = e.int(Bin::Sub, m, one);
    let below_infinity = e.k(0x7F7F_FFFF);
    let inexact = e.cmp(pred::IULT, m, below_infinity);
    let zero = e.k(0);
    let low = e.int(Bin::And, sb, one);
    let even = e.cmp(pred::EQ, low, zero);
    let signs = e.int(Bin::Xor, sb, errb);
    let nearer = e.cmp(pred::SLT, signs, zero);
    let down = e.int(Bin::Sub, sb, one);
    let up = e.int(Bin::Add, sb, one);
    let step = e.select(nearer, down, up);
    let odd = e.select(even, step, sb);
    let r = e.select(inexact, odd, sb);
    e.as_float(r)
}

pub(super) fn legacy_product<E: Fops>(e: &mut E, a: E::V, b: E::V) -> E::V {
    let m = e.float(Bin::Mul, a, b);
    let zero = e.kf(0);
    let az = e.cmp(pred::OEQ, a, zero);
    let bz = e.cmp(pred::OEQ, b, zero);
    let z = e.int(Bin::Or, az, bz);
    e.select(z, zero, m)
}

#[cfg(test)]
mod numbers {
    use super::Fops;
    use crate::emit::bitcode::Bin;
    use super::super::narrow16::tests::Numbers;

    fn flushed(n: &Numbers, x: u32) -> u32 {
        if n.flush && x & 0x7F80_0000 == 0 { x & 0x8000_0000 } else { x }
    }

    impl Fops for Numbers {
        type V = u32;

        fn k(&mut self, x: u32) -> u32 {
            x
        }

        fn kf(&mut self, bits: u32) -> u32 {
            bits
        }

        fn int(&mut self, op: Bin, a: u32, b: u32) -> u32 {
            match op {
                Bin::Add => a.wrapping_add(b),
                Bin::Sub => a.wrapping_sub(b),
                Bin::Shl => a.wrapping_shl(b),
                Bin::LShr => a.wrapping_shr(b),
                Bin::And => a & b,
                Bin::Or => a | b,
                Bin::Xor => a ^ b,
                other => panic!("{other:?} is not used here"),
            }
        }

        fn float(&mut self, op: Bin, a: u32, b: u32) -> u32 {
            let (a, b) = (f32::from_bits(flushed(self, a)), f32::from_bits(flushed(self, b)));
            let r = match op {
                Bin::Add => a + b,
                Bin::Sub => a - b,
                Bin::Mul => a * b,
                other => panic!("{other:?} is not a float operation here"),
            };
            flushed(self, r.to_bits())
        }

        fn cmp(&mut self, p: u8, a: u32, b: u32) -> u32 {
            u32::from(if p < 16 {
                let (a, b) = (f32::from_bits(flushed(self, a)), f32::from_bits(flushed(self, b)));
                if a.is_nan() || b.is_nan() {
                    p & 8 != 0
                } else {
                    p & 1 != 0 && a == b || p & 2 != 0 && a > b || p & 4 != 0 && a < b
                }
            } else {
                let (sa, sb) = (a as i32, b as i32);
                match p {
                    32 => a == b,
                    33 => a != b,
                    34 => a > b,
                    35 => a >= b,
                    36 => a < b,
                    37 => a <= b,
                    38 => sa > sb,
                    39 => sa >= sb,
                    40 => sa < sb,
                    41 => sa <= sb,
                    other => panic!("no comparison {other}"),
                }
            })
        }

        fn select(&mut self, c: u32, a: u32, b: u32) -> u32 {
            if c != 0 { a } else { b }
        }

        fn bits(&mut self, f: u32) -> u32 {
            f
        }

        fn as_float(&mut self, x: u32) -> u32 {
            x
        }

        fn max_min(&mut self, max: bool, a: u32, b: u32) -> u32 {
            let (a, b) = (flushed(self, a), flushed(self, b));
            let nan = |x: u32| x & 0x7FFF_FFFF > 0x7F80_0000;
            let r = match (nan(a), nan(b)) {
                (true, true) => a | 0x0040_0000,
                (true, false) => b,
                (false, true) => a,
                _ => {
                    let (fa, fb) = (f32::from_bits(a), f32::from_bits(b));
                    if fa == fb && a != b {
                        if max { 0x8000_0000 } else { 0 }
                    } else if (fa > fb) == max {
                        a
                    } else {
                        b
                    }
                }
            };
            flushed(self, r)
        }
    }
}
