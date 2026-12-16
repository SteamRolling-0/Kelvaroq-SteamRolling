// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Op, Shape, buddies};
use crate::ir::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Symbol {
    Unknown,
    Const(u32),
    Own(Value),
    Uniform(Value),
    Partial(Partial),
    Double { sum: DoubleSum, high: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Partial {
    pub op: Option<Op>,
    pub src: Value,
    pub mask: Value,
    pub ident: u32,
    pub lanes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DoubleSum {
    pub lo: Value,
    pub hi: Value,
    pub mask: Value,
    pub lanes: u64,
}

impl Symbol {
    pub(super) fn masked_input(src: Value, mask: Value, ident: u32, lane: usize) -> Symbol {
        Symbol::Partial(Partial {
            op: None,
            src,
            mask,
            ident,
            lanes: 1 << lane,
        })
    }
}

pub(super) fn combine(op: Op, a: Symbol, b: Symbol) -> Symbol {
    match (a, b) {
        (Symbol::Const(k), _) if op.has_identity(k) => b,
        (_, Symbol::Const(k)) if op.has_identity(k) => a,
        (Symbol::Partial(x), Symbol::Partial(y)) => {
            merge_partials(op, x, y).map_or(Symbol::Unknown, Symbol::Partial)
        }
        _ => Symbol::Unknown,
    }
}

fn merge_partials(op: Op, x: Partial, y: Partial) -> Option<Partial> {
    let takes = |p: &Partial| p.op.is_none_or(|o| o == op);
    let same_input = x.src == y.src && x.mask == y.mask && x.ident == y.ident;
    let once = x.lanes & y.lanes == 0 || !op.counts_duplicates();
    let in_order = op != Op::AddH || buddies(x.lanes, y.lanes);
    let fits = same_input && op.has_identity(x.ident) && takes(&x) && takes(&y);
    (fits && once && in_order).then_some(Partial {
        op: Some(op),
        lanes: x.lanes | y.lanes,
        ..x
    })
}

pub(super) fn subtract(a: Symbol, b: Symbol) -> Symbol {
    let (Symbol::Partial(x), Symbol::Partial(y)) = (a, b) else {
        return Symbol::Unknown;
    };
    let is_sum = |p: &Partial| p.op.is_none_or(|o| o == Op::AddU) && p.ident == 0;
    let inside = y.lanes & !x.lanes == 0;
    if !(is_sum(&x) && is_sum(&y) && x.src == y.src && x.mask == y.mask && inside) {
        return Symbol::Unknown;
    }
    match x.lanes & !y.lanes {
        0 => Symbol::Const(0),
        rest => Symbol::Partial(Partial {
            op: Some(Op::AddU),
            lanes: rest,
            ..x
        }),
    }
}

pub(super) fn read_double(lo: Symbol, hi: Symbol) -> Option<DoubleSum> {
    match (lo, hi) {
        (Symbol::Partial(a), Symbol::Partial(b))
            if a.op.is_none()
                && b.op.is_none()
                && a.ident == 0
                && b.ident == 0
                && a.mask == b.mask
                && a.lanes == b.lanes =>
        {
            Some(DoubleSum {
                lo: a.src,
                hi: b.src,
                mask: a.mask,
                lanes: a.lanes,
            })
        }
        (
            Symbol::Double {
                sum: low,
                high: false,
            },
            Symbol::Double { sum, high: true },
        ) if low == sum => Some(sum),
        _ => None,
    }
}

pub(super) fn sum_doubles(a: DoubleSum, b: DoubleSum) -> Option<DoubleSum> {
    let same = a.lo == b.lo && a.hi == b.hi && a.mask == b.mask;
    (same && a.lanes & b.lanes == 0).then_some(DoubleSum {
        lanes: a.lanes | b.lanes,
        ..a
    })
}

pub(super) fn shape_uniform(s: Symbol, all: u64) -> Option<Shape> {
    match s {
        Symbol::Const(k) => Some(Shape::K(k)),
        Symbol::Own(x) | Symbol::Uniform(x) => Some(Shape::Value(x)),
        Symbol::Partial(Partial {
            op: Some(op),
            src,
            mask,
            ident,
            lanes,
        }) if lanes == all => Some(Shape::Active(op, src, mask, ident)),
        Symbol::Double { sum, high } if sum.lanes == all => {
            Some(Shape::ActiveF64(sum.lo, sum.hi, sum.mask, high))
        }
        _ => None,
    }
}

pub(super) fn shape_lanes(lanes: &[Symbol]) -> Option<Shape> {
    if let Some(masked) = shape_masked(lanes) {
        return Some(masked);
    }
    let first = lanes[0];
    if lanes.iter().all(|s| *s == first) {
        return shape_uniform(first, u64::MAX >> (64 - lanes.len()));
    }
    shape_prefix(lanes)
}

fn shape_masked(lanes: &[Symbol]) -> Option<Shape> {
    let Symbol::Partial(p) = lanes[0] else {
        return None;
    };
    let own =
        |(lane, s): (usize, &Symbol)| *s == Symbol::masked_input(p.src, p.mask, p.ident, lane);
    lanes
        .iter()
        .enumerate()
        .all(own)
        .then_some(Shape::Masked(p.src, p.mask, p.ident))
}

fn shape_prefix(lanes: &[Symbol]) -> Option<Shape> {
    let mut common = None;
    let mut op = None;
    for (lane, s) in lanes.iter().enumerate() {
        let part = match *s {
            Symbol::Partial(part) => part,
            Symbol::Const(_) if lane == 0 => continue,
            _ => return None,
        };
        let below = (1u64 << lane) - 1;
        let inclusive = if part.lanes == below | (1 << lane) {
            true
        } else if part.lanes == below && lane > 0 {
            false
        } else {
            return None;
        };
        if part.op.is_none() && part.lanes.count_ones() != 1 {
            return None;
        }
        let this = (part.src, part.mask, part.ident, inclusive);
        if *common.get_or_insert(this) != this {
            return None;
        }
        if let Some(named) = part.op
            && *op.get_or_insert(named) != named
        {
            return None;
        }
    }
    let ((src, mask, ident, inclusive), op) = (common?, op?);
    let starts = match lanes[0] {
        Symbol::Partial(_) => inclusive,
        Symbol::Const(k) => !inclusive && k == ident,
        _ => false,
    };
    (starts && op.has_identity(ident)).then_some(Shape::Prefix(op, src, mask, ident, inclusive))
}
