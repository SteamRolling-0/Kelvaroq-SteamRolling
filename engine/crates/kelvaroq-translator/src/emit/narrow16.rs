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
