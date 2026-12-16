// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use super::{
    Attr, Bin, Cast, Const, Func, MdDef, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred,
    successors,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};

mod flow;
#[cfg(test)]
mod flow_tests;

pub const DEAD: u32 = 1;
pub const FOLD: u32 = 2;
pub const REUSE: u32 = 4;
pub const FACTS: u32 = 8;
pub const LOADS: u32 = 16;
pub const FIXED: u32 = 64;
pub const FIRST: u32 = 32;
pub const NARROW: u32 = 128;
pub const HOIST: u32 = 256;
pub const BOUNDS: u32 = 512;
pub const FLAT: u32 = 1024;
pub const CHAIN: u32 = 2048;
pub const FLOW: u32 = FLAT | CHAIN;
pub const MODULE: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED | HOIST | BOUNDS;
pub const ALL: u32 = MODULE | FIRST | NARROW;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    pub wave_ops: bool,
    pub int64: bool,
    pub typed_uav_loads: bool,
    pub heap_views: bool,
    pub heap_samplers: bool,
    pub atomic64: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Bin(u8, V, V),
    Cast(u8, Ty, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
    Gep(Ty, V, Vec<V>),
    Load(V),
}

struct Tree {
    order: Vec<usize>,
    children: Vec<Vec<usize>>,
    preds: Vec<Vec<usize>>,
}

fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

#[derive(Default)]
struct Facts {
    bits: HashMap<V, bool>,
    compares: HashMap<(u8, V, V), bool>,
}

#[derive(Default)]
struct Learned {
    bits: Vec<V>,
    compares: Vec<(u8, V, V)>,
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

const RANGE_DEPTH: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Range {
    max: u64,
    bits: u64,
}

impl Range {
    fn any(bits: u32) -> Self {
        Range { max: mask(bits), bits: mask(bits) }
    }

    fn up_to(max: u64) -> Self {
        Range { max, bits: fill(max) }
    }

    fn below(bits: u64) -> Self {
        Range { max: bits, bits }
    }

    fn or(self, other: Self) -> Self {
        Range { max: self.max.max(other.max), bits: self.bits | other.bits }
    }
}

fn fill(x: u64) -> u64 {
    if x == 0 { 0 } else { u64::MAX >> x.leading_zeros() }
}

#[cfg(test)]
thread_local! {
    pub(super) static BROKEN: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

const BREAK_ADD: u8 = 1;
const BREAK_JOIN: u8 = 2;
const BREAK_SIDES: u8 = 3;
const BREAK_EFFECT: u8 = 4;
const BREAK_EDGE: u8 = 5;

fn broken(which: u8) -> bool {
    #[cfg(test)]
    let on = BROKEN.get() == which;
    #[cfg(not(test))]
    let on = {
        let _ = which;
        false
    };
    on
}

pub(crate) fn handle_index_kind() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_HANDLE_INDEX_KIND.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("KELVAROQ_HANDLE_INDEX_KIND").is_none_or(|v| v.to_str().map(str::trim) != Some("0"))
    })
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_HANDLE_INDEX_KIND: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

const UNIFORM_INDEX: u8 = 1;
const NONUNIFORM_INDEX: u8 = 2;

fn fuse(kinds: &mut Option<Vec<u8>>, i: u32, v: V) -> bool {
    let (Some(kinds), V::Inst(j)) = (kinds.as_mut(), v) else {
        return true;
    };
    let mine = kinds.get(i as usize).copied().unwrap_or(0);
    if mine == 0 {
        return true;
    }
    let Some(theirs) = kinds.get_mut(j as usize) else {
        return true;
    };
    if *theirs != 0 && *theirs != mine {
        return false;
    }
    *theirs = mine;
    true
}

fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    Pure,
    Reads,
    Lanes,
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy") || name.starts_with("getDimensions") =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    pub(crate) fn optimise(&mut self, passes: u32) {
        let passes = if crate::emit::exact::on(crate::emit::exact::Piece::Bounds) { passes } else { passes & !BOUNDS };
        self.rounds(passes);
        if passes & HOIST != 0 && self.hoist() && passes & (REUSE | FIXED) != 0 {
            self.merge(passes);
        }
        if passes & FLOW != 0 && self.flow(passes) {
            self.rounds(passes);
        }
        if passes & DEAD != 0 {
            self.drop_dead();
        }
    }

    fn rounds(&mut self, passes: u32) {
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED | BOUNDS) == 0 {
            return;
        }
        for _ in 0..4 {
            let mut changed = self.merge(passes);
            if passes & FOLD != 0 {
                changed |= self.prune();
            }
            if !changed {
                break;
            }
        }
    }

    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            children,
            preds,
        }
    }

    fn learn(&self, v: V, holds: bool, facts: &mut Facts, learned: &mut Learned, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits.contains_key(&v) {
            return;
        }
        facts.bits.insert(v, holds);
        learned.bits.push(v);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, learned, depth - 1);
                self.learn(b, true, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, learned, depth - 1);
                self.learn(b, false, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, learned, depth - 1);
            }
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    learned.compares.push(key);
                }
            }
            _ => {}
        }
    }

    fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    _ => None,
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let V::Const(c) = x else { return None };
                        let to_float = matches!(self.types[ty.0 as usize], TypeDef::Float);
                        match self.consts[c as usize].1 {
                            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                                Some(self.f32(bits as u32))
                            }
                            Const::Float(bits) if self.int_bits(ty) == Some(32) => {
                                Some(self.int_const(ty, i64::from(bits as i32)))
                            }
                            _ => None,
                        }
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn idle(&self, i: u32) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        let bits = self.int_bits(ty)?;
        let (a, b) = match &self.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) => (*a, *b),
            Op::Call(f, args) if self.umin(*f, args) => (args[1], args[2]),
            _ => return None,
        };
        let min = matches!(self.insts[i as usize].op, Op::Call(..));
        for (x, k) in [(a, b), (b, a)] {
            let Some((_, k)) = self.int_k(k) else { continue };
            let r = self.range(x, RANGE_DEPTH);
            let idle = if min { r.max <= k } else { r.bits & !k & mask(bits) == 0 };
            if idle {
                return Some(x);
            }
        }
        None
    }

    fn umin(&self, f: u32, args: &[V]) -> bool {
        self.funcs[f as usize].name == "dx.op.binary.i32" && args.len() == 3 && self.int_value(args[0]) == Some(40)
    }

    fn range(&self, v: V, depth: u32) -> Range {
        let Some(bits) = self.int_bits(self.type_of(v)) else {
            return Range::any(64);
        };
        let any = Range::any(bits);
        if let Some((_, k)) = self.int_k(v) {
            return Range { max: k, bits: k };
        }
        let V::Inst(i) = v else { return any };
        if depth == 0 {
            return any;
        }
        let d = depth - 1;
        let all = mask(bits);
        let r = match &self.insts[i as usize].op {
            Op::Cmp(..) => Range { max: 1, bits: 1 },
            Op::Bin(op, a, b) => {
                let (x, y) = (self.range(*a, d), self.range(*b, d));
                let k = self.int_k(*b).map(|k| k.1).filter(|&k| k < u64::from(bits));
                match op {
                    Bin::And => {
                        let set = x.bits & y.bits;
                        Range { max: x.max.min(y.max).min(set), bits: set }
                    }
                    Bin::Or | Bin::Xor => Range::below(x.bits | y.bits),
                    Bin::Add if broken(BREAK_ADD) => Range::up_to(x.max.wrapping_add(y.max) & all),
                    Bin::Add => match x.max.checked_add(y.max).filter(|&s| s <= all) {
                        Some(s) => Range::up_to(s),
                        None => any,
                    },
                    Bin::Mul => match x.max.checked_mul(y.max).filter(|&p| p <= all) {
                        Some(p) => Range::up_to(p),
                        None => any,
                    },
                    Bin::Shl => match k {
                        Some(k) => {
                            let set = x.bits << k & all;
                            match x.max.checked_shl(k as u32).filter(|&m| m >> k == x.max && m <= all) {
                                Some(m) => Range { max: m.min(set), bits: set },
                                None => Range::below(set),
                            }
                        }
                        None => any,
                    },
                    Bin::LShr => match k {
                        Some(k) => Range { max: x.max >> k, bits: x.bits >> k },
                        None => Range::up_to(x.max),
                    },
                    Bin::AShr if x.max >> (bits - 1) == 0 => match k {
                        Some(k) => Range { max: x.max >> k, bits: x.bits >> k },
                        None => Range::up_to(x.max),
                    },
                    Bin::UDiv => match self.int_k(*b) {
                        Some((_, k)) if k != 0 => Range::up_to(x.max / k),
                        _ => any,
                    },
                    _ => any,
                }
            }
            Op::Cast(op, x) => {
                let from = self.int_bits(self.type_of(*x));
                match (op, from) {
                    (Cast::ZExt, Some(_)) => self.range(*x, d),
                    (Cast::SExt, Some(f)) => {
                        let r = self.range(*x, d);
                        if r.max >> (f - 1) == 0 { r } else { any }
                    }
                    (Cast::Trunc, Some(_)) => {
                        let r = self.range(*x, d);
                        if r.max <= all { r } else { Range::below(r.bits & all) }
                    }
                    _ => any,
                }
            }
            Op::Select(_, t, f) => self.range(*t, d).or(self.range(*f, d)),
            Op::Phi(incoming) => {
                let take = if broken(BREAK_JOIN) { 1 } else { incoming.len() };
                incoming[..take.min(incoming.len())]
                    .iter()
                    .map(|&(x, _)| self.range(x, d))
                    .reduce(Range::or)
                    .unwrap_or(any)
            }
            Op::Call(f, args) if self.funcs[*f as usize].name == "dx.op.binary.i32" && args.len() == 3 => {
                let (x, y) = (self.range(args[1], d), self.range(args[2], d));
                match self.int_value(args[0]) {
                    Some(40) => Range { max: x.max.min(y.max), bits: (x.bits | y.bits) & Range::up_to(x.max.min(y.max)).bits },
                    Some(39) => x.or(y),
                    _ => any,
                }
            }
            _ => any,
        };
        Range { max: r.max.min(all), bits: r.bits & all }
    }

    fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    fn stores_to_buffers(&self) -> bool {
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            let Op::Call(f, _) = &self.insts[i as usize].op else {
                return false;
            };
            let name = self.funcs[*f as usize].name.as_str();
            let name = name.strip_prefix("dx.op.").unwrap_or(name);
            name.starts_with("bufferStore") || name.starts_with("rawBufferStore") || name.starts_with("atomic")
        })
    }

    fn index_kinds(&self) -> Option<Vec<u8>> {
        if !handle_index_kind() {
            return None;
        }
        let made = *self.func_ids.get("dx.op.createHandleFromHeap")?;
        let mut kinds = vec![0u8; self.insts.len()];
        let mut any = false;
        for &i in self.blocks.iter().flat_map(|blk| &blk.body) {
            if let Op::Call(f, args) = &self.insts[i as usize].op
                && *f == made
                && let (Some(&V::Inst(x)), Some(&n)) = (args.get(1), args.get(3))
            {
                let nonuniform = self.int_k(n).is_none_or(|k| k.1 != 0);
                kinds[x as usize] |= if nonuniform { NONUNIFORM_INDEX } else { UNIFORM_INDEX };
                any = true;
            }
        }
        any.then_some(kinds)
    }

    #[cfg(test)]
    pub(crate) fn heap_handle_indices(&self) -> Vec<(V, bool)> {
        let reached = self.reached();
        let made = self.func_ids.get("dx.op.createHandleFromHeap").copied();
        let mut out = Vec::new();
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in &blk.body {
                if let Op::Call(f, args) = &self.insts[i as usize].op
                    && Some(*f) == made
                    && let (Some(&x), Some(&n)) = (args.get(1), args.get(3))
                {
                    out.push((x, self.int_k(n).is_none_or(|k| k.1 != 0)));
                }
            }
        }
        out
    }

    fn fixed_read(&self, i: u32, every: bool) -> bool {
        let call = |v: V, name: &str| -> Option<&[V]> {
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (self.funcs[*f as usize].name == name).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        let name = name.strip_prefix("dx.op.").unwrap_or(name);
        if !(name.starts_with("rawBufferLoad") || name.starts_with("bufferLoad")) {
            return false;
        }
        if every {
            return true;
        }
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, "dx.op.annotateHandle")?;
            let made = call(*annotated.get(1)?, "dx.op.createHandleFromBinding")?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(tables.contains(&field(0)?) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
        };
        binding().unwrap_or(false)
    }

    fn key(&self, i: u32) -> Option<Key> {
        let inst = &self.insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && self.int_bits(inst.ty).is_some();
                let (a, b) = if commutes && b < a {
                    (*b, *a)
                } else {
                    (*a, *b)
                };
                Key::Bin(*op as u8, a, b)
            }
            Op::Cast(op, v) => Key::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => Key::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => Key::Select(*c, *t, *f),
            Op::Extract(a, n) => Key::Extract(*a, *n),
            Op::Call(f, args) => Key::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => Key::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => Key::Load(*p),
            _ => return None,
        })
    }

    fn merge(&mut self, passes: u32) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let fixed = (passes & FIXED != 0).then(|| !self.stores_to_buffers());
        let mut kinds = self.index_kinds();
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one)
                            && fuse(&mut kinds, p, v)
                        {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        let mut known: HashMap<Key, V> = HashMap::new();
        let mut read: HashMap<Key, V> = HashMap::new();
        let mut facts = Facts::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(Vec<Key>, Learned),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(keys, learned) => {
                    for k in keys {
                        known.remove(&k);
                    }
                    for v in learned.bits {
                        facts.bits.remove(&v);
                    }
                    for k in learned.compares {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let mut added = Vec::new();
            let mut learned = Learned::default();
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, &mut learned, 8);
            }
            let known_bit = |facts: &Facts, v: V| match facts.bits.get(&v) {
                Some(true) => yes,
                Some(false) => no,
                None => v,
            };
            read.clear();
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                let mut joins: HashMap<Vec<(usize, V)>, V> = HashMap::new();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = incoming
                        .iter()
                        .map(|&(v, from)| (from, resolve(&repl, v)))
                        .collect();
                    key.sort();
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) if fuse(&mut kinds, p, first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        Some(_) => {}
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    let bit = known_bit(&facts, v);
                    changed |= bit != v;
                    bit
                });
                if let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                    && fuse(&mut kinds, i, v)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                if passes & BOUNDS != 0
                    && let Some(v) = self.idle(i)
                    && fuse(&mut kinds, i, v)
                {
                    crate::emit::fired("EXACT-BOUNDS");
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(&effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed.is_some_and(|every| self.fixed_read(i, every)),
                    _ => false,
                };
                if unchanging && let Some(key) = self.key(i) {
                    match known.get(&key) {
                        Some(&first) if fuse(&mut kinds, i, first) => {
                            repl[i as usize] = Some(first);
                            changed = true;
                            continue;
                        }
                        Some(_) => {}
                        None => {
                            known.insert(key.clone(), V::Inst(i));
                            added.push(key);
                        }
                    }
                }
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Some(key) = self.key(i)
                {
                    match read.get(&key) {
                        Some(&first) if fuse(&mut kinds, i, first) => {
                            repl[i as usize] = Some(first);
                            changed = true;
                            continue;
                        }
                        Some(_) => {}
                        None => {
                            read.insert(key, V::Inst(i));
                        }
                    }
                }
                if class == Effect::Writes {
                    read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = known_bit(&facts, resolve(&repl, c));
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(added, learned));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    fn hoist(&mut self) -> bool {
        use std::collections::HashSet;
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let mut idom = vec![usize::MAX; n];
        for &b in &tree.order {
            for &c in &tree.children[b] {
                idom[c] = b;
            }
        }
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        let mut block_of = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                block_of[i as usize] = b;
            }
        }
        let mut loops: Vec<(usize, Vec<bool>)> = Vec::new();
        for &h in &tree.order {
            let latches: Vec<usize> = tree.preds[h].iter().copied().filter(|&p| dominates(h, p)).collect();
            if latches.is_empty() {
                continue;
            }
            let mut inside = vec![false; n];
            inside[h] = true;
            let mut stack = latches;
            while let Some(x) = stack.pop() {
                if !inside[x] {
                    inside[x] = true;
                    stack.extend(tree.preds[x].iter().copied());
                }
            }
            loops.push((h, inside));
        }
        loops.sort_by_key(|(h, inside)| (inside.iter().filter(|&&x| x).count(), *h));
        let mut moved = false;
        for (h, inside) in &loops {
            let h = *h;
            let mut outside = tree.preds[h].iter().copied().filter(|&p| !inside[p]);
            let (Some(pre), None) = (outside.next(), outside.next()) else {
                continue;
            };
            if !matches!(self.blocks[pre].term, Some(Term::Br(to)) if to == h) {
                continue;
            }
            let exits: Vec<usize> = tree
                .order
                .iter()
                .copied()
                .filter(|&x| inside[x])
                .filter(|&x| {
                    let term = self.blocks[x].term;
                    !matches!(term, Some(Term::Br(_) | Term::CondBr(..)))
                        || successors(term).iter().any(|&s| !inside[s])
                })
                .collect();
            if exits.is_empty() {
                continue;
            }
            let blocks: Vec<usize> = tree.order.iter().copied().filter(|&b| inside[b]).collect();
            let reads: Vec<u32> = blocks
                .iter()
                .filter(|&&b| exits.iter().all(|&x| dominates(b, x)))
                .flat_map(|&b| self.blocks[b].body.iter().copied())
                .filter(|&i| self.class(&effects, i) == Effect::Reads && self.fixed_read(i, false))
                .collect();
            if reads.is_empty() {
                continue;
            }
            let mut feeds: HashSet<u32> = HashSet::new();
            let mut stack: Vec<u32> = reads.clone();
            while let Some(i) = stack.pop() {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(j) = v
                        && block_of[j as usize] != usize::MAX
                        && inside[block_of[j as usize]]
                        && self.movable(&effects, j)
                        && feeds.insert(j)
                    {
                        stack.push(j);
                    }
                });
            }
            let reads: HashSet<u32> = reads.into_iter().collect();
            let mut out: HashSet<u32> = HashSet::new();
            loop {
                let mut again = false;
                for &b in &blocks {
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        let (mut invariant, mut made_from_out) = (true, false);
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(j) = v {
                                let at = block_of[j as usize];
                                invariant &= at == usize::MAX || !inside[at];
                                made_from_out |= out.contains(&j);
                            }
                        });
                        let goes = invariant
                            && (reads.contains(&i)
                                || self.movable(&effects, i) && (feeds.contains(&i) || made_from_out));
                        if goes {
                            self.blocks[pre].body.push(i);
                            block_of[i as usize] = pre;
                            out.insert(i);
                            again = true;
                        } else {
                            kept.push(i);
                        }
                    }
                    self.blocks[b].body = kept;
                }
                if !again {
                    break;
                }
                moved = true;
            }
        }
        moved
    }

    fn movable(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Bin(op, ..) => !matches!(op, Bin::UDiv | Bin::SDiv | Bin::URem),
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, _) => {
                effects[*f as usize] == Effect::Pure
                    && matches!(
                        self.funcs[*f as usize].name.as_str(),
                        "dx.op.binary.i32"
                            | "dx.op.createHandleFromHeap"
                            | "dx.op.createHandleFromBinding"
                            | "dx.op.annotateHandle"
                    )
            }
            _ => false,
        }
    }

    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    fn drop_dead(&mut self) {
        let effects = self.effects();
        let reached = self.reached();
        let live = self.alive(&effects, &reached);
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        self.drop_unused_functions();
        self.drop_unused_tables();
    }

    fn alive(&self, effects: &[Effect], reached: &[bool]) -> Vec<bool> {
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        live
    }

    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let annotation = |h: V| -> Option<(i64, i64)> {
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if self.funcs[*f as usize].name != "dx.op.annotateHandle" {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.int64 |= wide(inst.ty);
                for_each_operand(&inst.op, |v| u.int64 |= wide(self.type_of(v)));
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if name.starts_with("wave") || name.starts_with("quad") {
                    u.wave_ops = true;
                } else if name == "createHandleFromHeap" {
                    match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    }
                } else if name.starts_with("atomic") && name.ends_with(".i64") {
                    u.atomic64 = true;
                } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                    u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                        |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                    );
                }
            }
        }
        u
    }

    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used[g as usize] => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used[*f as usize]
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }
}
