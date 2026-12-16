// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::bitcode::{Bin, pred};
use super::fops::Fops;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Fixed = 0,
    Same = 1,
    Constant = 2,
    Abs = 3,
    MaxZero = 4,
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static COUNTS: std::cell::Cell<[u32; 5]> = const { std::cell::Cell::new([0; 5]) };
}

pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_MIN_MAX_FORMS").is_none_or(|v| v != "0"))
}

pub(super) fn count(_form: Form) {
    #[cfg(test)]
    COUNTS.with(|c| {
        let mut n = c.get();
        n[_form as usize] += 1;
        c.set(n);
    });
}

pub(super) fn fixed<E: Fops>(e: &mut E, max: bool, a: E::V, b: E::V, forms: bool, ftz: bool) -> E::V {
    let r = e.max_min(max, a, b);
    let (ia, ib) = (e.bits(a), e.bits(b));
    let either = e.int(Bin::Or, ia, ib);
    let magnitude = e.k(if forms { 0x7F80_0000 } else { 0x7FFF_FFFF });
    let either = e.int(Bin::And, either, magnitude);
    let zero = e.k(0);
    let zeros = e.cmp(pred::EQ, either, zero);
    let sign = e.int(if max { Bin::And } else { Bin::Or }, ia, ib);
    if !forms {
        let signed = e.as_float(sign);
        return e.select(zeros, signed, r);
    }
    let top = e.k(0x8000_0000);
    if ftz {
        let sign = e.int(Bin::And, sign, top);
        let signed = e.as_float(sign);
        return e.select(zeros, signed, r);
    }
    let ir = e.bits(r);
    let exponent = e.int(Bin::And, ir, magnitude);
    let flushed = e.cmp(pred::EQ, exponent, zero);
    let sign = e.select(zeros, sign, ir);
    let sign = e.int(Bin::And, sign, top);
    let signed = e.as_float(sign);
    e.select(flushed, signed, r)
}

pub(super) fn max_zero<E: Fops>(e: &mut E, x: E::V) -> E::V {
    let zero = e.kf(0);
    let above = e.cmp(pred::OGT, x, zero);
    e.select(above, x, zero)
}

pub(super) fn med3<E: Fops>(e: &mut E, a: E::V, b: E::V, c: E::V) -> E::V {
    let lo = e.max_min(false, a, b);
    let hi = e.max_min(true, a, b);
    let t = e.max_min(false, hi, c);
    let median = e.max_min(true, lo, t);
    let least = e.max_min(false, lo, c);
    let nan_a = is_nan(e, a);
    let nan_b = is_nan(e, b);
    let nan_c = is_nan(e, c);
    let nan_ab = e.int(Bin::Or, nan_a, nan_b);
    let nan = e.int(Bin::Or, nan_ab, nan_c);
    e.select(nan, least, median)
}

fn is_nan<E: Fops>(e: &mut E, f: E::V) -> E::V {
    let bits = e.bits(f);
    let mask = e.k(0x7FFF_FFFF);
    let magnitude = e.int(Bin::And, bits, mask);
    let infinity = e.k(0x7F80_0000);
    e.cmp(pred::IUGT, magnitude, infinity)
}
