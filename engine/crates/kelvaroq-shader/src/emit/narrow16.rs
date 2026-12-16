// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::bitcode::{Bin, Cast, V, pred};
use super::Lower;

pub(super) trait Ops {
    type V: Copy;
    fn k(&mut self, x: u32) -> Self::V;
    fn bin(&mut self, op: Bin, a: Self::V, b: Self::V) -> Self::V;
    fn cmp(&mut self, p: u8, a: Self::V, b: Self::V) -> Self::V;
    fn select(&mut self, c: Self::V, a: Self::V, b: Self::V) -> Self::V;
    fn zext(&mut self, c: Self::V) -> Self::V;
    fn scaled(&mut self, a: Self::V, rtz: bool) -> Self::V;
}

fn sign_and_magnitude<E: Ops>(e: &mut E, x: E::V) -> (E::V, E::V) {
    let (k16, high) = (e.k(16), e.k(0x8000));
    let t = e.bin(Bin::LShr, x, k16);
    let sign = e.bin(Bin::And, t, high);
    let m = e.k(0x7FFF_FFFF);
    (sign, e.bin(Bin::And, x, m))
}

fn quiet_nan<E: Ops>(e: &mut E, a: E::V) -> E::V {
    let k13 = e.k(13);
    let payload = e.bin(Bin::LShr, a, k13);
    let (low10, quiet) = (e.k(0x3FF), e.k(0x7E00));
    let payload = e.bin(Bin::And, payload, low10);
    e.bin(Bin::Or, payload, quiet)
}

pub(super) fn long<E: Ops>(e: &mut E, x: E::V, rtz: bool) -> E::V {
    let (sign, a) = sign_and_magnitude(e, x);
    let (k13, k31) = (e.k(13), e.k(31));
    let bias = e.k(0x3800_0000);
    let rebased = e.bin(Bin::Sub, a, bias);
    let normal = if rtz {
        e.bin(Bin::LShr, rebased, k13)
    } else {
        let one = e.k(1);
        let lsb = e.bin(Bin::LShr, rebased, k13);
        let lsb = e.bin(Bin::And, lsb, one);
        let half = e.k(0xFFF);
        let up = e.bin(Bin::Add, rebased, half);
        let up = e.bin(Bin::Add, up, lsb);
        e.bin(Bin::LShr, up, k13)
    };
    let (inf, big) = (e.k(0x7C00), e.k(if rtz { 0x7BFF } else { 0x7C00 }));
    let over = e.cmp(pred::IUGE, normal, inf);
    let normal = e.select(over, big, normal);
    let infinity = e.k(0x7F80_0000);
    let is_inf = e.cmp(pred::EQ, a, infinity);
    let normal = e.select(is_inf, inf, normal);
    let k23 = e.k(23);
    let exp = e.bin(Bin::LShr, a, k23);
    let k126 = e.k(126);
    let s = e.bin(Bin::Sub, k126, exp);
    let far = e.cmp(pred::IUGT, s, k31);
    let s = e.select(far, k31, s);
    let (frac, hidden, zero) = (e.k(0x7F_FFFF), e.k(0x80_0000), e.k(0));
    let mant = e.bin(Bin::And, a, frac);
    let mant = e.bin(Bin::Or, mant, hidden);
    let f32_denormal = e.cmp(pred::EQ, exp, zero);
    let mant = e.select(f32_denormal, zero, mant);
    let q = e.bin(Bin::LShr, mant, s);
    let den = if rtz {
        q
    } else {
        let one = e.k(1);
        let s1 = e.bin(Bin::Sub, s, one);
        let half = e.bin(Bin::LShr, mant, s1);
        let half = e.bin(Bin::And, half, one);
        let below = e.bin(Bin::Shl, one, s1);
        let below = e.bin(Bin::Sub, below, one);
        let rest = e.bin(Bin::And, mant, below);
        let rest = e.cmp(pred::NE, rest, zero);
        let rest = e.zext(rest);
        let lsb = e.bin(Bin::And, q, one);
        let tie = e.bin(Bin::Or, rest, lsb);
        let up = e.bin(Bin::And, half, tie);
        e.bin(Bin::Add, q, up)
    };
    let min_normal = e.k(0x3880_0000);
    let small = e.cmp(pred::IULT, a, min_normal);
    let r = e.select(small, den, normal);
    let is_nan = e.cmp(pred::IUGT, a, infinity);
    let nan = quiet_nan(e, a);
    let r = e.select(is_nan, nan, r);
    e.bin(Bin::Or, r, sign)
}

pub(super) fn short<E: Ops>(e: &mut E, x: E::V, rtz: bool) -> E::V {
    let (sign, a) = sign_and_magnitude(e, x);
    let k13 = e.k(13);
    let bias = e.k(0x3800_0000);
    let rebased = e.bin(Bin::Sub, a, bias);
    let normal = if rtz {
        e.bin(Bin::LShr, rebased, k13)
    } else {
        let one = e.k(1);
        let lsb = e.bin(Bin::LShr, rebased, k13);
        let lsb = e.bin(Bin::And, lsb, one);
        let half = e.k(0xFFF);
        let up = e.bin(Bin::Add, rebased, half);
        let up = e.bin(Bin::Add, up, lsb);
        e.bin(Bin::LShr, up, k13)
    };
    let den = e.scaled(a, rtz);
    let min_normal = e.k(0x3880_0000);
    let small = e.cmp(pred::IULT, a, min_normal);
    let r = e.select(small, den, normal);
    let (inf, big) = (e.k(0x7C00), e.k(if rtz { 0x7BFF } else { 0x7C00 }));
    let over = e.cmp(pred::IUGE, r, inf);
    let r = e.select(over, big, r);
    let infinity = e.k(0x7F80_0000);
    let r = if rtz {
        let is_inf = e.cmp(pred::EQ, a, infinity);
        e.select(is_inf, inf, r)
    } else {
        r
    };
    let is_nan = e.cmp(pred::IUGT, a, infinity);
    let nan = quiet_nan(e, a);
    let r = e.select(is_nan, nan, r);
    e.bin(Bin::Or, r, sign)
}

pub(super) struct Emit<'l, 'a>(pub(super) &'l mut Lower<'a>);

impl Ops for Emit<'_, '_> {
    type V = V;

    fn k(&mut self, x: u32) -> V {
        self.0.s.m.i32(x)
    }

    fn bin(&mut self, op: Bin, a: V, b: V) -> V {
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

    fn zext(&mut self, cond: V) -> V {
        let (c, i32t) = (self.0.cur, self.0.s.t.i32);
        self.0.s.m.cast(c, Cast::ZExt, cond, i32t)
    }

    fn scaled(&mut self, a: V, rtz: bool) -> V {
        let c = self.0.cur;
        let f = self.0.as_float(a);
        let k = self.0.s.m.f32(16_777_216.0f32.to_bits());
        let f = self.0.s.m.bin(c, Bin::Mul, f, k);
        let f = if rtz { f } else { self.0.unary(26, f) };
        let i32t = self.0.s.t.i32;
        self.0.s.m.cast(c, Cast::FpToUi, f, i32t)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{Ops, long, short};
    use crate::emit::bitcode::{Bin, pred};

    pub(in super::super) struct Numbers {
        pub(in super::super) flush: bool,
    }

    impl Ops for Numbers {
        type V = u32;

        fn k(&mut self, x: u32) -> u32 {
            x
        }

        fn bin(&mut self, op: Bin, a: u32, b: u32) -> u32 {
            match op {
                Bin::Add => a.wrapping_add(b),
                Bin::Sub => a.wrapping_sub(b),
                Bin::Shl => a.wrapping_shl(b),
                Bin::LShr => a.wrapping_shr(b),
                Bin::And => a & b,
                Bin::Or => a | b,
                other => panic!("{other:?} is not used by the narrowing"),
            }
        }

        fn cmp(&mut self, p: u8, a: u32, b: u32) -> u32 {
            u32::from(match p {
                pred::EQ => a == b,
                pred::NE => a != b,
                pred::IUGT => a > b,
                pred::IUGE => a >= b,
                pred::IULT => a < b,
                other => panic!("comparison {other} is not used by the narrowing"),
            })
        }

        fn select(&mut self, c: u32, a: u32, b: u32) -> u32 {
            if c != 0 { a } else { b }
        }

        fn zext(&mut self, c: u32) -> u32 {
            c
        }

        fn scaled(&mut self, a: u32, rtz: bool) -> u32 {
            let a = if self.flush && a < 0x0080_0000 { 0 } else { a };
            let f = f32::from_bits(a) * 16_777_216.0;
            let f = if self.flush && f.to_bits() & 0x7F80_0000 == 0 { 0.0 } else { f };
            let f = if rtz { f } else { f.round_ties_even() };
            f as u32
        }
    }

    fn reference(x: u32, rtz: bool) -> u32 {
        let sign = (x >> 16) & 0x8000;
        let a = x & 0x7FFF_FFFF;
        if a > 0x7F80_0000 {
            return sign | 0x7E00 | ((a >> 13) & 0x3FF);
        }
        if a == 0x7F80_0000 {
            return sign | 0x7C00;
        }
        if a < 0x0080_0000 {
            return sign;
        }
        let exp = (a >> 23) as i32;
        let m = u64::from((a & 0x7F_FFFF) | 0x80_0000);
        let (units, shift) = if exp < 113 { (m, 126 - exp) } else { (m, 13) };
        let shift = shift.min(63) as u32;
        let q = units >> shift;
        let rest = units & ((1u64 << shift) - 1);
        let half = 1u64 << (shift - 1);
        let q = if rtz || rest < half || (rest == half && q & 1 == 0) { q } else { q + 1 };
        let r = if exp < 113 {
            q as u32
        } else {
            (((exp - 112) as u32) << 10) + (q as u32 - 0x400)
        };
        let r = if r >= 0x7C00 { if rtz { 0x7BFF } else { 0x7C00 } } else { r };
        sign | r
    }

    fn inputs() -> impl Iterator<Item = u32> {
        let mut mantissas: Vec<u32> = vec![0, 1, 0x7F_FFFF, 0x40_0000, 0x3F_FFFF];
        for bit in 0..23 {
            mantissas.extend([1 << bit, (1 << bit) - 1, (1 << bit) + 1, 0x7F_FFFF ^ (1 << bit)]);
            for lsb in [0u32, 1] {
                let tie = (1u32 << bit) | (lsb << (bit + 1));
                mantissas.extend([tie, tie.wrapping_sub(1), tie + 1]);
            }
        }
        let mut seed = 0x9E37_79B9u32;
        for _ in 0..512 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            mantissas.push(seed & 0x7F_FFFF);
        }
        mantissas.retain(|&m| m <= 0x7F_FFFF);
        (0..512u32).flat_map(move |top| {
            let m = mantissas.clone();
            m.into_iter().map(move |mantissa| top << 23 | mantissa)
        })
    }

    #[test]
    fn both_forms_give_the_reference_bits() {
        for rtz in [false, true] {
            for x in inputs() {
                let want = reference(x, rtz);
                let old = long(&mut Numbers { flush: false }, x, rtz);
                assert_eq!(old, want, "long form, {x:#010x}, toward zero {rtz}");
                for flush in [false, true] {
                    let new = short(&mut Numbers { flush }, x, rtz);
                    assert_eq!(new, want, "short form, {x:#010x}, toward zero {rtz}, denormals flushed {flush}");
                }
            }
        }
    }

    #[test]
    fn known_halves() {
        let n = |x: f32, rtz: bool| short(&mut Numbers { flush: false }, x.to_bits(), rtz);
        assert_eq!(n(1.0, false), 0x3C00);
        assert_eq!(n(-2.0, false), 0xC000);
        assert_eq!(n(65504.0, false), 0x7BFF);
        assert_eq!(n(65519.99, false), 0x7BFF);
        assert_eq!(n(65520.0, false), 0x7C00);
        assert_eq!(n(65520.0, true), 0x7BFF);
        assert_eq!(n(f32::INFINITY, true), 0x7C00);
        assert_eq!(n(f32::NEG_INFINITY, false), 0xFC00);
        assert_eq!(n(-0.0, false), 0x8000);
        assert_eq!(n(2f32.powi(-24), false), 0x0001);
        assert_eq!(n(2f32.powi(-25), false), 0x0000);
        assert_eq!(n(3.0 * 2f32.powi(-25), false), 0x0002);
        assert_eq!(n(3.0 * 2f32.powi(-25), true), 0x0001);
        assert_eq!(n(f32::from_bits(0x387F_FFFF), false), 0x0400);
        assert_eq!(n(f32::from_bits(0x387F_FFFF), true), 0x03FF);
        assert_eq!(short(&mut Numbers { flush: false }, 0x7F80_2001, false), 0x7E01);
        assert_eq!(short(&mut Numbers { flush: false }, 0xFFC0_0000, true), 0xFE00);
    }

    #[test]
    #[ignore = "2^32 inputs: run with --release -- --ignored"]
    fn both_forms_agree_on_every_f32() {
        std::thread::scope(|scope| {
            for part in 0..16u32 {
                scope.spawn(move || {
                    for rtz in [false, true] {
                        for x in part << 28..=(part << 28 | 0x0FFF_FFFF) {
                            let old = long(&mut Numbers { flush: false }, x, rtz);
                            let new = short(&mut Numbers { flush: false }, x, rtz);
                            let flushed = short(&mut Numbers { flush: true }, x, rtz);
                            assert!(
                                old == new && new == flushed,
                                "{x:#010x}, toward zero {rtz}: {old:#06x} {new:#06x} {flushed:#06x}"
                            );
                        }
                    }
                });
            }
        });
    }
}
