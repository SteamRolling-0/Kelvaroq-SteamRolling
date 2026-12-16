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
mod guarded;
#[cfg(test)]
mod reduction_tests;
mod table;
mod wide;
#[cfg(test)]
mod wide_tests;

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
pub(crate) const GUARDED_VALUES: u32 = 1 << 12;
pub(crate) const HEAP_SIGN: u32 = 1 << 13;
pub(crate) const TABLE_BASE: u32 = 1 << 14;
pub(crate) const WIDE_READS: u32 = 1 << 15;

pub(crate) fn reductions() -> u32 {
    static PASSES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PASSES.get_or_init(|| reduction_mask(|name| std::env::var(name).ok()))
}

fn reduction_mask(value: impl Fn(&str) -> Option<String>) -> u32 {
    [
        ("KELVAROQ_SHADER_GUARDED_VALUES", GUARDED_VALUES, false),
        ("KELVAROQ_SHADER_HEAP_SIGN", HEAP_SIGN, false),
        ("KELVAROQ_SHADER_TABLE_BASE", TABLE_BASE, false),
        ("KELVAROQ_SHADER_WIDE_READS", WIDE_READS, false),
    ]
    .into_iter()
    .filter(|&(name, _, on)| {
        let set = value(name);
        let set = set.as_deref().map(str::trim);
        if on {
            set != Some("0")
        } else {
            set == Some("1")
        }
    })
    .fold(0, |set, (_, bit, _)| set | bit)
}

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
        if passes & WIDE_READS != 0 {
            self.wide_reads();
        }
        if passes & DEAD != 0 {
            if passes & GUARDED_VALUES != 0 {
                self.guarded_values();
            }
            if passes & (HEAP_SIGN | TABLE_BASE) != 0 {
                self.table_words(passes);
            }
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

#[cfg(test)]
mod tests {
    use super::{HOIST, MODULE, Op};
    use crate::emit::bitcode::{Attr, Bin, Cast, Module, Term, V, pred};
    use crate::emit::shader::{SLOT_TABLES, Shader};

    pub(super) fn check_ssa(m: &Module) {
        let tree = m.dominator_tree();
        let n = m.blocks.len();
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
        let mut at = vec![(usize::MAX, usize::MAX); m.insts.len()];
        for &b in &tree.order {
            for (k, &i) in m.blocks[b].phis.iter().chain(&m.blocks[b].body).enumerate() {
                at[i as usize] = (b, k);
            }
        }
        for &b in &tree.order {
            let phis = m.blocks[b].phis.len();
            for (k, &i) in m.blocks[b].phis.iter().chain(&m.blocks[b].body).enumerate() {
                if let Op::Phi(incoming) = &m.insts[i as usize].op {
                    for &(v, from) in incoming {
                        if let V::Inst(j) = v {
                            assert!(dominates(at[j as usize].0, from), "join %{i} reads %{j} on an edge it does not reach");
                        }
                    }
                    continue;
                }
                super::for_each_operand(&m.insts[i as usize].op, |v| {
                    if let V::Inst(j) = v {
                        let (jb, jk) = at[j as usize];
                        assert!(jb != usize::MAX, "%{i} reads %{j}, which no block holds");
                        assert!(
                            jb != b && dominates(jb, b) || jb == b && (jk < k || jk < phis),
                            "%{i} (block {b}) reads %{j} (block {jb}) before it is made"
                        );
                    }
                });
            }
        }
    }

    struct Made {
        s: Shader,
        pre: usize,
        header: usize,
    }

    fn access(s: &mut Shader, block: usize, addr: V) -> V {
        let i32t = s.t.i32;
        let (five, two) = (s.m.i32(5), s.m.i32(2));
        let index = s.m.bin(block, Bin::LShr, addr, five);
        let byte = s.m.bin(block, Bin::Shl, index, two);
        let h = s.root_srv_handle(SLOT_TABLES);
        let (iu, mask, align) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
        let res = s.t.res_ret;
        let r = s.op(block, "rawBufferLoad.f32", Attr::ReadOnly, res, 139, &[h, byte, iu, mask, align]);
        let f = s.m.extract(block, r, 0);
        let slot = s.m.cast(block, Cast::Bitcast, f, i32t);
        let view = s.heap_handle(block, slot, false, false, (11, 0));
        let r = s.op(block, "rawBufferLoad.f32", Attr::ReadOnly, res, 139, &[view, slot, iu, mask, align]);
        s.m.extract(block, r, 0)
    }

    fn keep(s: &mut Shader, block: usize, x: V) {
        let zero = s.m.i32(0);
        let h = s.heap_handle(block, zero, false, false, (11 | 0x1000, 0));
        let (i32t, void) = (s.t.i32, s.t.void);
        let x = s.m.cast(block, Cast::Bitcast, x, i32t);
        let (iu, mask, align) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
        s.op(block, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[h, zero, iu, x, iu, iu, iu, mask, align]);
    }

    fn do_while(body: impl FnOnce(&mut Shader, V, usize) -> usize) -> Made {
        let mut s = Shader::new(false);
        let i32t = s.t.i32;
        let entry = s.entry;
        let pre = s.m.new_block();
        let header = s.m.new_block();
        let exit = s.m.new_block();
        s.m.terminate(entry, Term::Br(pre));
        s.m.terminate(pre, Term::Br(header));
        let counter = s.m.phi(header, i32t);
        let last = body(&mut s, counter, header);
        let one = s.m.i32(1);
        let next = s.m.bin(last, Bin::Add, counter, one);
        let ten = s.m.i32(10);
        let go_on = s.m.cmp(last, pred::IULT, next, ten);
        s.m.terminate(last, Term::CondBr(go_on, header, exit));
        let zero = s.m.i32(0);
        s.m.set_phi(counter, vec![(zero, pre), (next, last)]);
        s.m.terminate(exit, Term::Ret);
        Made { s, pre, header }
    }

    fn table_address(s: &mut Shader, block: usize) -> V {
        let ud = s.m.i32(3);
        let k = s.m.i32(32);
        s.m.bin(block, Bin::Mul, ud, k)
    }

    fn calls_in(m: &Module, block: usize, name: &str) -> usize {
        m.blocks[block]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == name))
            .count()
    }

    #[test]
    fn a_table_read_in_every_iteration_moves_before_the_loop() {
        let mut made = do_while(|s, _, header| {
            let addr = table_address(s, header);
            let x = access(s, header, addr);
            keep(s, header, x);
            header
        });
        made.s.m.optimise(HOIST);
        let m = &made.s.m;
        check_ssa(m);
        assert_eq!(calls_in(m, made.pre, "dx.op.rawBufferLoad.f32"), 1, "the table read");
        assert_eq!(calls_in(m, made.pre, "dx.op.createHandleFromHeap"), 1);
        assert_eq!(calls_in(m, made.header, "dx.op.rawBufferLoad.f32"), 1, "the title's read");
        assert_eq!(calls_in(m, made.header, "dx.op.rawBufferStore.i32"), 1);
        let mut made = do_while(|s, _, header| {
            let addr = table_address(s, header);
            let x = access(s, header, addr);
            keep(s, header, x);
            header
        });
        made.s.m.optimise(MODULE);
        check_ssa(&made.s.m);
        assert_eq!(calls_in(&made.s.m, made.pre, "dx.op.rawBufferLoad.f32"), 1);
    }

    #[test]
    fn a_read_that_depends_on_the_iteration_stays() {
        let mut made = do_while(|s, counter, header| {
            let k = s.m.i32(32);
            let addr = s.m.bin(header, Bin::Mul, counter, k);
            let x = access(s, header, addr);
            keep(s, header, x);
            header
        });
        made.s.m.optimise(HOIST);
        check_ssa(&made.s.m);
        assert_eq!(calls_in(&made.s.m, made.pre, "dx.op.rawBufferLoad.f32"), 0);
        assert_eq!(calls_in(&made.s.m, made.header, "dx.op.rawBufferLoad.f32"), 2);
    }

    #[test]
    fn a_read_some_iterations_skip_stays() {
        let mut then_block = 0;
        let mut made = do_while(|s, counter, header| {
            let then = s.m.new_block();
            let latch = s.m.new_block();
            let one = s.m.i32(1);
            let odd = s.m.bin(header, Bin::And, counter, one);
            let zero = s.m.i32(0);
            let c = s.m.cmp(header, pred::NE, odd, zero);
            s.m.terminate(header, Term::CondBr(c, then, latch));
            let addr = table_address(s, then);
            let x = access(s, then, addr);
            keep(s, then, x);
            s.m.terminate(then, Term::Br(latch));
            then_block = then;
            latch
        });
        made.s.m.optimise(HOIST);
        check_ssa(&made.s.m);
        assert_eq!(calls_in(&made.s.m, made.pre, "dx.op.rawBufferLoad.f32"), 0);
        assert_eq!(calls_in(&made.s.m, then_block, "dx.op.rawBufferLoad.f32"), 2);
        assert!(made.s.m.blocks[made.pre].body.is_empty(), "nothing moved for a read that stays");
    }

    #[test]
    fn a_loop_entered_from_two_blocks_keeps_its_reads() {
        let mut made = do_while(|s, _, header| {
            let addr = table_address(s, header);
            let x = access(s, header, addr);
            keep(s, header, x);
            header
        });
        let entry = made.s.entry;
        let t = made.s.m.bool(true);
        made.s.m.terminate(entry, Term::CondBr(t, made.pre, made.header));
        let header = made.header;
        let counter = made.s.m.blocks[header].phis[0];
        if let Op::Phi(incoming) = &mut made.s.m.insts[counter as usize].op {
            let zero = incoming[0].0;
            incoming.push((zero, entry));
        }
        made.s.m.optimise(HOIST);
        check_ssa(&made.s.m);
        assert_eq!(calls_in(&made.s.m, made.pre, "dx.op.rawBufferLoad.f32"), 0);
    }

    #[test]
    fn nested_loops_move_the_read_out_of_both() {
        let mut s = Shader::new(false);
        let i32t = s.t.i32;
        let entry = s.entry;
        let [pre, outer, inner_pre, inner, latch, exit] = [(); 6].map(|_| s.m.new_block());
        s.m.terminate(entry, Term::Br(pre));
        s.m.terminate(pre, Term::Br(outer));
        let i = s.m.phi(outer, i32t);
        s.m.terminate(outer, Term::Br(inner_pre));
        s.m.terminate(inner_pre, Term::Br(inner));
        let j = s.m.phi(inner, i32t);
        let addr = table_address(&mut s, inner);
        let x = access(&mut s, inner, addr);
        keep(&mut s, inner, x);
        let (one, ten, zero) = (s.m.i32(1), s.m.i32(10), s.m.i32(0));
        let j1 = s.m.bin(inner, Bin::Add, j, one);
        let more = s.m.cmp(inner, pred::IULT, j1, ten);
        s.m.terminate(inner, Term::CondBr(more, inner, latch));
        s.m.set_phi(j, vec![(zero, inner_pre), (j1, inner)]);
        let i1 = s.m.bin(latch, Bin::Add, i, one);
        let again = s.m.cmp(latch, pred::IULT, i1, ten);
        s.m.terminate(latch, Term::CondBr(again, outer, exit));
        s.m.set_phi(i, vec![(zero, pre), (i1, latch)]);
        s.m.terminate(exit, Term::Ret);
        s.m.optimise(HOIST);
        check_ssa(&s.m);
        assert_eq!(calls_in(&s.m, pre, "dx.op.rawBufferLoad.f32"), 1, "out of both loops");
        assert_eq!(calls_in(&s.m, inner_pre, "dx.op.rawBufferLoad.f32"), 0);
        assert_eq!(calls_in(&s.m, inner, "dx.op.rawBufferLoad.f32"), 1, "the title's read");
    }
}

#[cfg(test)]
mod pass_tests {
    use super::*;

    pub(super) struct Kit {
        pub(super) m: Module,
        pub(super) b: usize,
        pub(super) pure: V,
        pub(super) reads: V,
        pub(super) writes: V,
    }

    pub(super) fn kit() -> Kit {
        kit_with(false)
    }

    pub(super) fn kit_with(three: bool) -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let pure = if three {
            let fty3 = m.func_ty(i32t, vec![i32t, i32t, i32t]);
            m.ptr(fty3);
            m.function("dx.op.binary.i32", fty3, Some(Attr::ReadNone), false)
        } else {
            m.function("dx.op.binary.i32", fty, Some(Attr::ReadNone), false)
        };
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        Kit {
            m,
            b,
            pure,
            reads,
            writes,
        }
    }

    fn body(m: &Module, b: usize) -> usize {
        m.blocks[b].body.len()
    }

    #[test]
    fn unread_results_without_effect_are_dropped() {
        let Kit {
            mut m,
            b,
            pure,
            reads,
            writes,
        } = kit();
        let (one, two) = (m.i32(1), m.i32(2));
        let used = m.call(b, reads, vec![one, two]);
        let dead = m.call(b, reads, vec![two, one]);
        let chain = m.bin(b, Bin::Add, dead, one);
        let _unread = m.call(b, pure, vec![chain, two]);
        let kept = m.bin(b, Bin::Add, used, two);
        m.call(b, writes, vec![kept, one]);
        m.terminate(b, Term::Ret);
        m.optimise(DEAD);
        assert_eq!(body(&m, b), 3, "the load, the add and the store");
        m.write();
    }

    #[test]
    fn branch_conditions_and_phi_cycles() {
        let Kit {
            mut m,
            b,
            reads,
            writes,
            ..
        } = kit();
        let i32t = m.int(32);
        let (zero, one) = (m.i32(0), m.i32(1));
        let (head, exit) = (m.new_block(), m.new_block());
        m.terminate(b, Term::Br(head));
        let count = m.phi(head, i32t);
        let idle = m.phi(head, i32t);
        let next = m.bin(head, Bin::Add, count, one);
        let idle_next = m.call(head, reads, vec![idle, one]);
        let more = m.cmp(head, pred::IULT, next, one);
        m.terminate(head, Term::CondBr(more, head, exit));
        m.set_phi(count, vec![(zero, b), (next, head)]);
        m.set_phi(idle, vec![(zero, b), (idle_next, head)]);
        m.call(exit, writes, vec![zero, one]);
        m.terminate(exit, Term::Ret);
        m.optimise(DEAD);
        assert_eq!(m.blocks[head].phis.len(), 1, "the counter");
        assert_eq!(body(&m, head), 2, "the step and the test");
        assert_eq!(body(&m, exit), 1);
        m.write();
    }

    #[test]
    fn wave_operations_have_no_effect_of_their_own() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
        let first = k.m.function(
            "dx.op.waveReadLaneFirst.i32",
            fty,
            Some(Attr::NoUnwind),
            false,
        );
        let barrier =
            k.m.function("dx.op.barrier", fty, Some(Attr::NoDuplicate), false);
        let one = k.m.i32(1);
        k.m.call(k.b, first, vec![one, one]);
        k.m.call(k.b, barrier, vec![one, one]);
        k.m.terminate(k.b, Term::Ret);
        k.m.optimise(DEAD);
        assert_eq!(body(&k.m, k.b), 1, "the barrier");
        let names: Vec<&str> = k.m.funcs.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["main", "dx.op.barrier"]);
        let Op::Call(f, _) = k.m.insts[k.m.blocks[k.b].body[0] as usize].op else {
            panic!("a call");
        };
        assert_eq!(k.m.funcs[f as usize].name, "dx.op.barrier");
        k.m.write();
    }

    fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(g, args) if m.funcs[*g as usize].name.contains("Store") => {
                    Some(args.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn constants_and_identities_fold() {
        let Kit {
            mut m,
            b,
            reads,
            writes,
            ..
        } = kit();
        let (i32t, f32t) = (m.int(32), m.float());
        let (zero, one, all) = (m.i32(0), m.i32(1), m.i32(u32::MAX));
        let x = m.call(b, reads, vec![one, one]);
        let a = m.bin(b, Bin::Add, x, zero);
        let a = m.bin(b, Bin::And, all, a);
        let a = m.bin(b, Bin::LShr, a, zero);
        let a = m.bin(b, Bin::Mul, a, one);
        let a = m.bin(b, Bin::Or, a, a);
        let f = m.cast(b, Cast::Bitcast, a, f32t);
        let a = m.cast(b, Cast::Bitcast, f, i32t);
        let k = m.i32(262168);
        let sixteen = m.i32(16);
        let k = m.bin(b, Bin::LShr, k, sixteen);
        let k127 = m.i32(127);
        let k = m.bin(b, Bin::And, k, k127);
        let minus8 = m.i32(-8i32 as u32);
        let s = m.bin(b, Bin::AShr, minus8, one);
        let k32 = m.i32(32);
        let wide = m.bin(b, Bin::Shl, one, k32);
        let c = m.cmp(b, pred::IULT, zero, one);
        let sel = m.select(b, c, a, wide);
        let same = m.select(b, c, sel, sel);
        m.call(b, writes, vec![same, k]);
        m.call(b, writes, vec![s, wide]);
        m.terminate(b, Term::Ret);
        m.optimise(FOLD | DEAD);
        assert_eq!(body(&m, b), 4, "the read, the wide shift and two stores");
        let four = m.i32(4);
        let minus4 = m.i32(-4i32 as u32);
        let stores = stores(&m, b);
        assert_eq!(stores, [vec![x, four], vec![minus4, wide]]);
        m.write();
    }

    #[test]
    fn float_arithmetic_is_not_folded() {
        let Kit {
            mut m, b, writes, ..
        } = kit();
        let f32t = m.float();
        let fty = m.func_ty(f32t, vec![f32t, f32t]);
        let input = m.function("dx.op.loadInput.f32", fty, Some(Attr::ReadNone), false);
        let (zero, one, two) = (m.f32(0), m.f32(1.0f32.to_bits()), m.f32(2.0f32.to_bits()));
        let x = m.call(b, input, vec![zero, zero]);
        let y = m.call(b, input, vec![one, one]);
        let a = m.bin(b, Bin::Add, x, zero);
        let p = m.bin(b, Bin::Mul, a, one);
        let xy = m.bin(b, Bin::Add, x, y);
        let yx = m.bin(b, Bin::Add, y, x);
        let nan = m.f32(f32::NAN.to_bits());
        let lt = m.cmp(b, pred::OLT, one, two);
        let eq = m.cmp(b, pred::OEQ, nan, nan);
        let une = m.cmp(b, pred::UNE, nan, one);
        let sel = m.select(b, lt, xy, yx);
        let sel = m.select(b, eq, p, sel);
        let sel = m.select(b, une, sel, p);
        m.call(b, writes, vec![sel, p]);
        m.terminate(b, Term::Ret);
        m.optimise(ALL);
        assert_eq!(body(&m, b), 6);
        assert_eq!(stores(&m, b), [[xy, p]]);
        m.write();
    }

    struct Diamond {
        k: Kit,
        x: V,
        y: V,
        c: V,
        then: usize,
        other: usize,
        join: usize,
    }

    fn diamond() -> Diamond {
        let mut k = kit();
        let (one, two) = (k.m.i32(1), k.m.i32(2));
        let x = k.m.call(k.b, k.reads, vec![one, one]);
        let y = k.m.call(k.b, k.reads, vec![two, two]);
        let c = k.m.cmp(k.b, pred::IULT, x, y);
        let (then, other, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(c, then, other));
        k.m.terminate(then, Term::Br(join));
        k.m.terminate(other, Term::Br(join));
        k.m.terminate(join, Term::Ret);
        Diamond {
            k,
            x,
            y,
            c,
            then,
            other,
            join,
        }
    }

    #[test]
    fn a_value_is_reused_below_its_block_and_not_beside_it() {
        let Diamond {
            k:
                Kit {
                    mut m,
                    b,
                    pure,
                    writes,
                    ..
                },
            x,
            y,
            then,
            other,
            join,
            ..
        } = diamond();
        let top = m.call(b, pure, vec![x, y]);
        m.call(b, writes, vec![top, top]);
        let again = m.call(then, pure, vec![x, y]);
        let side = m.bin(then, Bin::Add, y, x);
        m.call(then, writes, vec![again, side]);
        let beside = m.bin(other, Bin::Add, x, y);
        m.call(other, writes, vec![beside, beside]);
        let after = m.bin(join, Bin::Add, x, y);
        m.call(join, writes, vec![after, after]);
        m.optimise(REUSE);
        assert_eq!(stores(&m, then), [[top, side]]);
        assert_eq!(body(&m, then), 2);
        assert_eq!(body(&m, other), 2);
        assert_eq!(body(&m, join), 2);
        m.write();
    }

    #[test]
    fn a_branch_taken_says_what_its_condition_is() {
        let Diamond {
            k:
                Kit {
                    mut m,
                    b,
                    reads,
                    writes,
                    ..
                },
            x,
            y,
            c,
            then,
            other,
            join,
        } = diamond();
        let three = m.i32(3);
        let d = m.call(b, reads, vec![three, three]);
        let d = m.cmp(b, pred::NE, d, three);
        let both = m.bin(b, Bin::And, c, d);
        let guard = m.bin(then, Bin::And, c, d);
        let old = m.select(then, guard, x, y);
        let not = m.cmp(then, pred::IUGE, x, y);
        let new = m.select(then, not, y, old);
        m.call(then, writes, vec![new, new]);
        let kept = m.select(other, c, x, y);
        m.call(other, writes, vec![kept, kept]);
        let open = m.select(join, c, x, y);
        m.call(join, writes, vec![open, open]);
        m.optimise(FOLD | FACTS);
        assert_eq!(body(&m, then), 2);
        let V::Inst(sel) = stores(&m, then)[0][0] else {
            panic!()
        };
        assert!(matches!(m.insts[sel as usize].op, Op::Select(g, a, z) if (g, a, z) == (d, x, y)));
        assert_eq!(stores(&m, other), [[y, y]]);
        assert_eq!(body(&m, join), 2);
        let _ = both;
        m.write();

        let Diamond {
            k:
                Kit {
                    mut m,
                    b,
                    reads,
                    writes,
                    ..
                },
            x,
            y,
            c,
            ..
        } = diamond();
        let three = m.i32(3);
        let d = m.call(b, reads, vec![three, three]);
        let d = m.cmp(b, pred::NE, d, three);
        let both = m.bin(b, Bin::And, c, d);
        let (inner, out) = (m.new_block(), m.new_block());
        m.terminate(b, Term::CondBr(both, inner, out));
        let a = m.select(inner, c, x, y);
        let z = m.select(inner, d, a, y);
        m.call(inner, writes, vec![z, z]);
        m.terminate(inner, Term::Br(out));
        let w = m.select(out, d, x, y);
        m.call(out, writes, vec![w, w]);
        m.terminate(out, Term::Ret);
        m.optimise(FOLD | FACTS);
        assert_eq!(stores(&m, inner), [[x, x]]);
        assert_eq!(body(&m, out), 2);
        m.write();
    }

    #[test]
    fn a_branch_on_a_constant_goes_one_way() {
        let Diamond {
            k: Kit {
                mut m, b, writes, ..
            },
            x,
            y,
            c,
            then,
            other,
            join,
        } = diamond();
        let i32t = m.int(32);
        let (deep, never, meet) = (m.new_block(), m.new_block(), m.new_block());
        m.terminate(then, Term::CondBr(c, deep, never));
        m.terminate(deep, Term::Br(meet));
        m.call(never, writes, vec![y, y]);
        m.terminate(never, Term::Br(meet));
        let p = m.phi(meet, i32t);
        m.set_phi(p, vec![(x, deep), (y, never)]);
        m.call(meet, writes, vec![p, p]);
        m.terminate(meet, Term::Br(join));
        let q = m.phi(join, i32t);
        m.set_phi(q, vec![(p, meet), (y, other)]);
        m.call(join, writes, vec![q, q]);
        m.optimise(ALL);
        assert!(matches!(m.blocks[then].term, Some(Term::Br(t)) if t == deep));
        assert_eq!(stores(&m, meet), [[x, x]]);
        assert!(m.blocks[meet].phis.is_empty());
        assert_eq!(body(&m, never), 0, "emptied: nothing reaches it");
        let Op::Phi(incoming) = &m.insts[m.blocks[join].phis[0] as usize].op else {
            panic!()
        };
        assert_eq!(incoming, &vec![(x, meet), (y, other)]);
        let _ = b;
        m.write();
    }

    #[test]
    fn a_read_is_reused_within_its_block_until_a_store() {
        let Diamond {
            k:
                Kit {
                    mut m,
                    b,
                    reads,
                    writes,
                    ..
                },
            x,
            y,
            then,
            ..
        } = diamond();
        let i32t = m.int(32);
        let one = m.i32(1);
        let again = m.call(b, reads, vec![one, one]);
        m.call(b, writes, vec![again, y]);
        let after = m.call(b, reads, vec![one, one]);
        let twice = m.call(b, reads, vec![one, one]);
        let sum = m.bin(b, Bin::Add, after, twice);
        m.call(b, writes, vec![sum, sum]);
        let below = m.call(then, reads, vec![one, one]);
        m.call(then, writes, vec![below, below]);
        let cfty = m.func_ty(i32t, vec![i32t, i32t]);
        let cb = m.function(
            "dx.op.cbufferLoadLegacy.i32",
            cfty,
            Some(Attr::ReadOnly),
            false,
        );
        let top = m.call(b, cb, vec![one, one]);
        m.call(b, writes, vec![top, top]);
        let under = m.call(then, cb, vec![one, one]);
        m.call(then, writes, vec![under, under]);
        m.optimise(REUSE | LOADS);
        let stores = stores(&m, b);
        assert_eq!(stores[0], [x, y], "the second read is the first");
        let V::Inst(sum) = stores[1][0] else { panic!() };
        assert!(
            matches!(m.insts[sum as usize].op, Op::Bin(Bin::Add, a, z) if a == after && z == after),
            "read again after the store, once"
        );
        assert_eq!(stores[2], [top, top]);
        assert_eq!(
            self::stores(&m, then),
            [vec![below, below], vec![top, top]]
        );
        m.write();
    }

    #[test]
    fn a_join_of_one_value_and_two_equal_joins() {
        let Diamond {
            k: Kit { mut m, writes, .. },
            x,
            y,
            then,
            other,
            join,
            ..
        } = diamond();
        let i32t = m.int(32);
        let one = m.phi(join, i32t);
        m.set_phi(one, vec![(x, then), (x, other)]);
        let p = m.phi(join, i32t);
        m.set_phi(p, vec![(x, then), (y, other)]);
        let q = m.phi(join, i32t);
        m.set_phi(q, vec![(y, other), (x, then)]);
        m.call(join, writes, vec![one, p]);
        let sum = m.bin(join, Bin::Add, p, q);
        m.call(join, writes, vec![sum, q]);
        m.optimise(FOLD | REUSE);
        assert_eq!(
            m.blocks[join].phis,
            [match p {
                V::Inst(i) => i,
                _ => unreachable!(),
            }]
        );
        let stores = stores(&m, join);
        assert_eq!(stores[0], [x, p]);
        assert_eq!(stores[1][1], p);
        m.write();
    }

    pub(super) fn run(m: &Module, inputs: &[u32]) -> Vec<(String, Vec<u64>)> {
        let mut vals: Vec<Option<u64>> = vec![None; m.insts.len()];
        let mut memory: [u64; 16] =
            std::array::from_fn(|i| u64::from(inputs[i % inputs.len()].rotate_left(i as u32 * 7)) ^ i as u64);
        let mut trace = Vec::new();
        let eval = |vals: &[Option<u64>], v: V| -> u64 {
            match v {
                V::Inst(i) => vals[i as usize].expect("a value defined before its use"),
                V::Const(c) => {
                    match (&m.consts[c as usize].1, m.int_bits(m.consts[c as usize].0)) {
                        (Const::Int(x), Some(bits)) => *x as u64 & mask(bits),
                        (Const::Float(bits), _) => u64::from(*bits),
                        _ => 0,
                    }
                }
                _ => panic!("a global or function as a value"),
            }
        };
        let (mut b, mut from) = (0usize, usize::MAX);
        for _ in 0..4000 {
            let blk = &m.blocks[b];
            let joined: Vec<(u32, u64)> = blk
                .phis
                .iter()
                .map(|&p| {
                    let Op::Phi(incoming) = &m.insts[p as usize].op else {
                        panic!("a join")
                    };
                    let v = incoming
                        .iter()
                        .find(|x| x.1 == from)
                        .expect("a value for the edge taken");
                    (p, eval(&vals, v.0))
                })
                .collect();
            for (p, x) in joined {
                vals[p as usize] = Some(x);
            }
            for &i in &blk.body {
                let inst = &m.insts[i as usize];
                let bits = m.int_bits(inst.ty);
                let float = |x: u64| f32::from_bits(x as u32);
                let r = match &inst.op {
                    Op::Bin(op, x, y) => {
                        let (x, y) = (eval(&vals, *x), eval(&vals, *y));
                        match bits {
                            Some(bits) => {
                                let r = match op {
                                    Bin::Add => x.wrapping_add(y),
                                    Bin::Sub => x.wrapping_sub(y),
                                    Bin::Mul => x.wrapping_mul(y),
                                    Bin::And => x & y,
                                    Bin::Or => x | y,
                                    Bin::Xor => x ^ y,
                                    Bin::Shl => x << y,
                                    Bin::LShr => x >> y,
                                    Bin::AShr => (signed(bits, x) >> y) as u64,
                                    _ => panic!("no divisions here"),
                                };
                                r & mask(bits)
                            }
                            None => {
                                let (x, y) = (float(x), float(y));
                                let r = match op {
                                    Bin::Add => x + y,
                                    Bin::Sub => x - y,
                                    _ => x * y,
                                };
                                u64::from(r.to_bits())
                            }
                        }
                    }
                    Op::Cmp(p, x, y) => {
                        let wide = m.int_bits(m.type_of(*x));
                        let (x, y) = (eval(&vals, *x), eval(&vals, *y));
                        let holds = match wide {
                            Some(bits) => {
                                let (sx, sy) = (signed(bits, x), signed(bits, y));
                                match *p {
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
                            }
                            None => {
                                let (x, y) = (float(x), float(y));
                                if x.is_nan() || y.is_nan() {
                                    p & 8 != 0
                                } else {
                                    (p & 1 != 0 && x == y)
                                        || (p & 2 != 0 && x > y)
                                        || (p & 4 != 0 && x < y)
                                }
                            }
                        };
                        u64::from(holds)
                    }
                    Op::Select(c, t, f) => {
                        if eval(&vals, *c) != 0 {
                            eval(&vals, *t)
                        } else {
                            eval(&vals, *f)
                        }
                    }
                    Op::Cast(op, x) => {
                        let from_bits = m.int_bits(m.type_of(*x));
                        let x = eval(&vals, *x);
                        match (op, from_bits, bits) {
                            (Cast::Bitcast, _, _) => x,
                            (Cast::ZExt, _, _) => x,
                            (Cast::SExt, Some(f), Some(t)) => signed(f, x) as u64 & mask(t),
                            (Cast::Trunc, _, Some(t)) => x & mask(t),
                            _ => panic!("a cast the generator does not make"),
                        }
                    }
                    Op::Call(f, args) => {
                        let a: Vec<u64> = args.iter().map(|&v| eval(&vals, v)).collect();
                        let name = m.funcs[*f as usize].name.as_str();
                        match name {
                            "dx.op.loadInput.i32" => {
                                u64::from(inputs[(a[0] ^ a[1]) as usize % inputs.len()])
                            }
                            "dx.op.binary.i32" if a.len() == 3 => {
                                let (x, y) = (a[1] & 0xFFFF_FFFF, a[2] & 0xFFFF_FFFF);
                                let (sx, sy) = (signed(32, x), signed(32, y));
                                match a[0] {
                                    37 => sx.max(sy) as u64 & 0xFFFF_FFFF,
                                    38 => sx.min(sy) as u64 & 0xFFFF_FFFF,
                                    39 => x.max(y),
                                    _ => x.min(y),
                                }
                            }
                            "dx.op.binary.i32" => a[0].min(a[1]),
                            "dx.op.cbufferLoadLegacy.i32" => u64::from(
                                inputs[a[0] as usize % inputs.len()].rotate_left(a[1] as u32 & 31),
                            ),
                            "dx.op.bufferLoad.i32" => memory[(a[0] ^ a[1]) as usize % 16],
                            "dx.op.waveReadLaneFirst.i32" => a[0] ^ a[1],
                            _ => {
                                memory[a[0] as usize % 16] = a[1];
                                trace.push((name.to_owned(), a));
                                0
                            }
                        }
                    }
                    _ => panic!("an instruction the generator does not make"),
                };
                vals[i as usize] = Some(r);
            }
            from = b;
            b = match blk.term.expect("a terminator") {
                Term::Ret => {
                    trace.push(("ret".into(), Vec::new()));
                    return trace;
                }
                Term::Br(t) => t,
                Term::CondBr(c, t, f) => {
                    if eval(&vals, c) != 0 {
                        t
                    } else {
                        f
                    }
                }
            };
        }
        trace.push(("still running".into(), Vec::new()));
        trace
    }

    struct Gen {
        k: Kit,
        rng: u64,
        regs: Vec<V>,
        conds: Vec<V>,
        cur: usize,
        input: V,
        table: V,
        wave: V,
        last: Option<(V, V)>,
        outputs: Option<V>,
        three: bool,
    }

    impl Gen {
        fn next(&mut self, n: u64) -> u64 {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            (self.rng >> 11) % n
        }

        fn reg(&mut self) -> V {
            let n = self.next(self.regs.len() as u64) as usize;
            self.regs[n]
        }

        fn value(&mut self) -> V {
            match self.next(4) {
                0 => {
                    let k = [0u32, 1, 2, 31, u32::MAX, 0x8000_0000, 7][self.next(7) as usize];
                    self.k.m.i32(k)
                }
                _ => self.reg(),
            }
        }

        fn cond(&mut self) -> V {
            let c = self.cur;
            let made = match self.next(6) {
                0 if !self.conds.is_empty() => {
                    let n = self.next(self.conds.len() as u64) as usize;
                    return self.conds[n];
                }
                1 if self.conds.len() > 1 => {
                    let (a, b) = (
                        self.next(self.conds.len() as u64),
                        self.next(self.conds.len() as u64),
                    );
                    let op = [Bin::And, Bin::Or, Bin::Xor][self.next(3) as usize];
                    self.k
                        .m
                        .bin(c, op, self.conds[a as usize], self.conds[b as usize])
                }
                2 if !self.conds.is_empty() => {
                    let n = self.next(self.conds.len() as u64) as usize;
                    let t = self.k.m.bool(true);
                    self.k.m.bin(c, Bin::Xor, self.conds[n], t)
                }
                _ => {
                    let p = pred::EQ + self.next(10) as u8;
                    let (x, y) = (self.reg(), self.value());
                    self.k.m.cmp(c, p, x, y)
                }
            };
            self.conds.push(made);
            made
        }

        fn statement(&mut self) {
            let c = self.cur;
            let d = self.next(self.regs.len() as u64) as usize;
            let i32t = self.k.m.int(32);
            let f32t = self.k.m.float();
            let r = match self.next(if self.three { 16 } else { 14 }) {
                0..=3 => {
                    let op = [Bin::Add, Bin::Sub, Bin::Mul, Bin::And, Bin::Or, Bin::Xor]
                        [self.next(6) as usize];
                    let (x, y) = (self.value(), self.value());
                    self.k.m.bin(c, op, x, y)
                }
                4 => {
                    let op = [Bin::Shl, Bin::LShr, Bin::AShr][self.next(3) as usize];
                    let x = self.value();
                    let by = self.next(32) as u32;
                    let by = self.k.m.i32(by);
                    self.k.m.bin(c, op, x, by)
                }
                5 | 6 => {
                    let g = self.cond();
                    let x = self.value();
                    self.k.m.select(self.cur, g, x, self.regs[d])
                }
                7 => {
                    let (x, y) = (self.value(), self.value());
                    let f = [self.k.pure, self.input, self.table, self.wave][self.next(4) as usize];
                    if self.three && f == self.k.pure {
                        let op = 37 + self.next(4) as u32;
                        let op = self.k.m.i32(op);
                        self.k.m.call(c, f, vec![op, x, y])
                    } else {
                        self.k.m.call(c, f, vec![x, y])
                    }
                }
                14 | 15 => {
                    let x = self.value();
                    let (field, bound) = match self.next(4) {
                        0 => {
                            let m = [0xFu32, 0xFF, 0xFFF, 0xFFFF][self.next(4) as usize];
                            let k = self.k.m.i32(m);
                            (self.k.m.bin(c, Bin::And, x, k), m)
                        }
                        1 => {
                            let by = 16 + self.next(16) as u32;
                            let k = self.k.m.i32(by);
                            (self.k.m.bin(c, Bin::LShr, x, k), u32::MAX >> by)
                        }
                        2 => {
                            let (m, k, add) = (0xFFu32, 16u32, [0u32, 15, 16, 0xFF00_0001][self.next(4) as usize]);
                            let (m, kk) = (self.k.m.i32(m), self.k.m.i32(k));
                            let t = self.k.m.bin(c, Bin::And, x, m);
                            let t = self.k.m.bin(c, Bin::Mul, t, kk);
                            let a = self.k.m.i32(add);
                            (self.k.m.bin(c, Bin::Add, t, a), (0xFF * 16u32).wrapping_add(add))
                        }
                        _ => {
                            let m = self.k.m.i32(0x3F);
                            let t = self.k.m.bin(c, Bin::And, x, m);
                            let i64t = self.k.m.int(64);
                            let w = self.k.m.cast(c, Cast::ZExt, t, i64t);
                            let by = self.k.m.int_const(i64t, 3);
                            let w = self.k.m.bin(c, Bin::Shl, w, by);
                            (self.k.m.cast(c, Cast::Trunc, w, i32t), 0x3F << 3)
                        }
                    };
                    let k = match self.next(3) {
                        0 => bound,
                        1 => bound.wrapping_sub(1),
                        _ => bound.wrapping_mul(2) | 1,
                    };
                    let k = self.k.m.i32(k);
                    if self.next(2) == 0 {
                        let umin = self.k.m.i32(40);
                        self.k.m.call(c, self.k.pure, vec![umin, field, k])
                    } else {
                        self.k.m.bin(c, Bin::And, field, k)
                    }
                }
                8 | 9 => {
                    let again = self.next(2) == 0;
                    let (x, y) = match self.last {
                        Some(last) if again => last,
                        _ => (self.value(), self.value()),
                    };
                    self.last = Some((x, y));
                    self.k.m.call(c, self.k.reads, vec![x, y])
                }
                10 if self.outputs.is_some() => return,
                10 => {
                    let (mut x, y) = (self.value(), self.value());
                    let there = self.next(2) == 0;
                    if let Some((a, b)) = self.last
                        && there
                    {
                        x = self.k.m.bin(c, Bin::Xor, a, b);
                    }
                    self.k.m.call(c, self.k.writes, vec![x, y]);
                    return;
                }
                11 => {
                    let (x, y) = (self.value(), self.value());
                    let (x, y) = (
                        self.k.m.cast(c, Cast::Bitcast, x, f32t),
                        self.k.m.cast(c, Cast::Bitcast, y, f32t),
                    );
                    let op = [Bin::Add, Bin::Sub, Bin::Mul][self.next(3) as usize];
                    let f = self.k.m.bin(c, op, x, y);
                    if self.next(2) == 0 {
                        let p = self.next(16) as u8;
                        let t = self.k.m.cmp(c, p, f, y);
                        self.conds.push(t);
                    }
                    self.k.m.cast(c, Cast::Bitcast, f, i32t)
                }
                12 => {
                    let g = self.cond();
                    self.k.m.cast(self.cur, Cast::ZExt, g, i32t)
                }
                _ => {
                    let x = self.value();
                    let f = self.k.m.cast(c, Cast::Bitcast, x, f32t);
                    self.k.m.cast(c, Cast::Bitcast, f, i32t)
                }
            };
            self.regs[d] = r;
        }

        fn code(&mut self, depth: u32) {
            for _ in 0..1 + self.next(6) {
                match self.next(8) {
                    0 | 1 if depth > 0 => self.branch(depth - 1),
                    2 if depth > 0 => self.repeat(depth - 1),
                    _ => self.statement(),
                }
            }
        }

        fn branch(&mut self, depth: u32) {
            let c = self.cond();
            let i32t = self.k.m.int(32);
            let (then, other, join) = (
                self.k.m.new_block(),
                self.k.m.new_block(),
                self.k.m.new_block(),
            );
            self.k.m.terminate(self.cur, Term::CondBr(c, then, other));
            let (before, known) = (self.regs.clone(), self.conds.len());
            self.cur = then;
            self.last = None;
            self.code(depth);
            let (then_regs, then_end) = (std::mem::replace(&mut self.regs, before), self.cur);
            self.k.m.terminate(then_end, Term::Br(join));
            self.conds.truncate(known);
            self.cur = other;
            self.last = None;
            if self.next(3) != 0 {
                self.code(depth);
            }
            let other_end = self.cur;
            self.k.m.terminate(other_end, Term::Br(join));
            self.conds.truncate(known);
            for (r, &t) in then_regs.iter().enumerate() {
                let p = self.k.m.phi(join, i32t);
                self.k
                    .m
                    .set_phi(p, vec![(t, then_end), (self.regs[r], other_end)]);
                self.regs[r] = p;
            }
            self.cur = join;
            self.last = None;
        }

        fn repeat(&mut self, depth: u32) {
            let i32t = self.k.m.int(32);
            let (head, exit) = (self.k.m.new_block(), self.k.m.new_block());
            let before = self.cur;
            self.k.m.terminate(before, Term::Br(head));
            let entering = self.regs.clone();
            let joins: Vec<V> = (0..self.regs.len())
                .map(|_| self.k.m.phi(head, i32t))
                .collect();
            let count = self.k.m.phi(head, i32t);
            self.regs = joins.clone();
            let known = self.conds.len();
            self.cur = head;
            self.last = None;
            self.code(depth);
            let one = self.k.m.i32(1);
            let next = self.k.m.bin(self.cur, Bin::Add, count, one);
            let limit = 1 + self.next(3) as u32;
            let limit = self.k.m.i32(limit);
            let mut more = self.k.m.cmp(self.cur, pred::IULT, next, limit);
            if self.next(2) == 0 {
                let c = self.cond();
                more = self.k.m.bin(self.cur, Bin::And, more, c);
            }
            let latch = self.cur;
            self.k.m.terminate(latch, Term::CondBr(more, head, exit));
            for (r, &p) in joins.iter().enumerate() {
                self.k
                    .m
                    .set_phi(p, vec![(entering[r], before), (self.regs[r], latch)]);
            }
            let zero = self.k.m.i32(0);
            self.k.m.set_phi(count, vec![(zero, before), (next, latch)]);
            self.conds.truncate(known);
            self.cur = exit;
            self.last = None;
        }
    }

    pub(super) fn random_program(seed: u64) -> Module {
        random_program_with(seed, false)
    }

    pub(super) fn random_program_with(seed: u64, outputs: bool) -> Module {
        random_program_of(seed, outputs, false)
    }

    pub(super) fn random_bounds_program(seed: u64) -> Module {
        random_program_of(seed, false, true)
    }

    fn random_program_of(seed: u64, outputs: bool, three: bool) -> Module {
        let mut k = kit_with(three);
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
        let input =
            k.m.function("dx.op.loadInput.i32", fty, Some(Attr::ReadNone), false);
        let table = k.m.function(
            "dx.op.cbufferLoadLegacy.i32",
            fty,
            Some(Attr::ReadOnly),
            false,
        );
        let wave = k.m.function(
            "dx.op.waveReadLaneFirst.i32",
            fty,
            Some(Attr::NoUnwind),
            false,
        );
        let b = k.b;
        let mut g = Gen {
            k,
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            regs: Vec::new(),
            conds: Vec::new(),
            cur: b,
            input,
            table,
            wave,
            last: None,
            outputs: None,
            three,
        };
        if outputs {
            let output = g.k.m.function("dx.op.storeOutput.i32", fty, Some(Attr::NoUnwind), false);
            g.outputs = Some(output);
        }
        for r in 0..5 {
            let (x, y) = (g.k.m.i32(r), g.k.m.i32(r * 3));
            let v = g.k.m.call(b, input, vec![x, y]);
            g.regs.push(v);
        }
        g.code(3);
        g.code(2);
        for r in 0..g.regs.len() {
            let at = g.k.m.i32(r as u32);
            let store = g.outputs.unwrap_or(g.k.writes);
            g.k.m.call(g.cur, store, vec![at, g.regs[r]]);
        }
        g.k.m.terminate(g.cur, Term::Ret);
        g.k.m
    }

    #[test]
    fn every_pass_leaves_what_random_programs_store() {
        let mut removed = 0;
        for seed in 1..=400u64 {
            let plain = random_program(seed);
            let inputs: Vec<Vec<u32>> = (0..6u32)
                .map(|n| {
                    (0..7u32)
                        .map(|i| match n {
                            0 => 0,
                            1 => i,
                            2 => u32::MAX - i,
                            _ => {
                                (seed as u32 ^ n)
                                    .wrapping_mul(0x9E37_79B9)
                                    .rotate_left(i * 5)
                                    ^ (i << 28)
                            }
                        })
                        .collect()
                })
                .collect();
            let expected: Vec<_> = inputs.iter().map(|i| run(&plain, i)).collect();
            let written: usize = plain
                .blocks
                .iter()
                .map(|b| b.body.len() + b.phis.len())
                .sum();
            for passes in [
                DEAD,
                FOLD,
                REUSE,
                FACTS,
                LOADS,
                FOLD | FACTS,
                FOLD | REUSE | DEAD,
                ALL,
            ] {
                let mut m = random_program(seed);
                m.optimise(passes);
                for (i, want) in inputs.iter().zip(&expected) {
                    assert_eq!(&run(&m, i), want, "seed {seed}, passes {passes}");
                }
                if passes == ALL {
                    let left: usize = m.blocks.iter().map(|b| b.body.len() + b.phis.len()).sum();
                    removed += written - left;
                }
                m.write();
            }
        }
        assert!(removed > 4000, "{removed} instructions removed");
    }

    #[test]
    fn join_edges_leave_what_random_programs_store() {
        let mut out = 0;
        for seed in 1..=400u64 {
            let inputs = inputs_of(seed);
            let plain = random_program(seed);
            let expected: Vec<_> = inputs.iter().map(|i| run(&plain, i)).collect();
            for passes in [0, ALL] {
                let mut m = random_program(seed);
                m.optimise(passes);
                out += m.join_edges();
                assert_eq!(m.join_edges(), 0, "seed {seed}, passes {passes}: a second time");
                m.single_latches();
                for (i, want) in inputs.iter().zip(&expected) {
                    assert_eq!(&run(&m, i), want, "seed {seed}, passes {passes}");
                }
                m.write();
            }
        }
        assert!(out > 400, "{out} blocks taken out");
    }

    pub(super) fn inputs_of(seed: u64) -> Vec<Vec<u32>> {
        (0..6u32)
            .map(|n| {
                (0..7u32)
                    .map(|i| match n {
                        0 => 0,
                        1 => i,
                        2 => u32::MAX - i,
                        _ => (seed as u32 ^ n).wrapping_mul(0x9E37_79B9).rotate_left(i * 5) ^ (i << 28),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn fixed_reads_leave_what_random_programs_store() {
        let mut fewer = 0usize;
        for seed in 1..=400u64 {
            let inputs = inputs_of(seed);
            for outputs in [true, false] {
                let plain = random_program_with(seed, outputs);
                let expected: Vec<_> = inputs.iter().map(|i| run(&plain, i)).collect();
                for passes in [REUSE | FIXED, REUSE | LOADS | FIXED, ALL | FIXED] {
                    let mut m = random_program_with(seed, outputs);
                    m.optimise(passes);
                    let mut without = random_program_with(seed, outputs);
                    without.optimise(passes & !FIXED);
                    let left = |m: &Module| m.blocks.iter().map(|b| b.body.len()).sum::<usize>();
                    fewer += left(&without).saturating_sub(left(&m));
                    for (i, want) in inputs.iter().zip(&expected) {
                        assert_eq!(&run(&m, i), want, "seed {seed}, outputs only {outputs}, passes {passes}");
                    }
                    m.write();
                }
            }
        }
        assert!(fewer > 0, "the pass shared nothing");
        eprintln!("FIXED-FUZZ {fewer} instructions fewer over 400 seeds x 3 pass sets");
    }

    fn clamps(m: &Module) -> (usize, usize) {
        let mut n = (0, 0);
        for b in &m.blocks {
            for &i in &b.body {
                match &m.insts[i as usize].op {
                    Op::Call(f, args) if m.umin(*f, args) => n.0 += 1,
                    Op::Bin(Bin::And, ..) => n.1 += 1,
                    _ => {}
                }
            }
        }
        n
    }

    fn fields() -> Module {
        let mut k = kit_with(true);
        let b = k.b;
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
        let input = k.m.function("dx.op.loadInput.i32", fty, Some(Attr::ReadNone), false);
        let (zero, one) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(b, input, vec![zero, one]);
        let kk = |m: &mut Module, v: u32| m.i32(v);
        let umin = kk(&mut k.m, 40);
        let mut stored = Vec::new();
        let (fff, k20) = (kk(&mut k.m, 0xFFF), kk(&mut k.m, 20));
        let a = k.m.bin(b, Bin::And, x, fff);
        stored.push(k.m.call(b, k.pure, vec![umin, a, fff]));
        let s = k.m.bin(b, Bin::LShr, x, k20);
        stored.push(k.m.bin(b, Bin::And, s, fff));
        let (ff, k16, k15) = (kk(&mut k.m, 0xFF), kk(&mut k.m, 16), kk(&mut k.m, 15));
        let t = k.m.bin(b, Bin::And, x, ff);
        let t = k.m.bin(b, Bin::Mul, t, k16);
        let t = k.m.bin(b, Bin::Add, t, k15);
        stored.push(k.m.call(b, k.pure, vec![umin, t, fff]));
        let k3f = kk(&mut k.m, 0x3F);
        let t = k.m.bin(b, Bin::And, x, k3f);
        let i64t = k.m.int(64);
        let w = k.m.cast(b, Cast::ZExt, t, i64t);
        let three = k.m.int_const(i64t, 3);
        let w = k.m.bin(b, Bin::Shl, w, three);
        let w = k.m.cast(b, Cast::Trunc, w, i32t);
        let k1ff = kk(&mut k.m, 0x1FF);
        stored.push(k.m.bin(b, Bin::And, w, k1ff));
        let ffe = kk(&mut k.m, 0xFFE);
        stored.push(k.m.call(b, k.pure, vec![umin, a, ffe]));
        let k7ff = kk(&mut k.m, 0x7FF);
        stored.push(k.m.bin(b, Bin::And, s, k7ff));
        stored.push(k.m.call(b, k.pure, vec![umin, x, fff]));
        for (n, v) in stored.into_iter().enumerate() {
            let at = kk(&mut k.m, n as u32);
            k.m.call(b, k.writes, vec![at, v]);
        }
        k.m.terminate(b, Term::Ret);
        k.m
    }

    #[test]
    fn a_minimum_its_operand_never_passes_and_a_mask_that_clears_nothing_give_the_operand() {
        let plain = fields();
        let mut m = fields();
        m.optimise(BOUNDS | DEAD);
        assert_eq!(clamps(&plain), (4, 6));
        assert_eq!(clamps(&m), (2, 4), "two clamps and two masks taken out");
        for seed in 0..64u32 {
            let inputs: Vec<u32> = (0..7).map(|i| (seed ^ i).wrapping_mul(0x9E37_79B9).rotate_left(seed + i)).collect();
            assert_eq!(run(&m, &inputs), run(&plain, &inputs), "seed {seed}");
        }
        m.write();
        crate::emit::exact::TEST_ON.set(Some(0));
        let mut off = fields();
        off.optimise(BOUNDS | DEAD);
        crate::emit::exact::TEST_ON.set(None);
        assert_eq!(clamps(&off), (4, 6));
    }

    fn witness(make: fn() -> Module, umins: usize, rule: u8, inputs: &[Vec<u32>]) {
        let plain = make();
        let mut good = make();
        good.optimise(BOUNDS | DEAD);
        assert_eq!(clamps(&good).0, umins, "the clamp stays");
        for i in inputs {
            assert_eq!(run(&good, i), run(&plain, i));
        }
        let mut bad = make();
        BROKEN.set(rule);
        bad.optimise(BOUNDS | DEAD);
        BROKEN.set(0);
        assert_eq!(clamps(&bad).0, umins - 1, "BREAK {rule}: the broken rule takes the clamp out");
        assert!(inputs.iter().any(|i| run(&bad, i) != run(&plain, i)), "BREAK {rule}: no input shows the broken rule");
    }

    fn overflowing_sum() -> Module {
        let mut k = kit_with(true);
        let b = k.b;
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
        let input = k.m.function("dx.op.loadInput.i32", fty, Some(Attr::ReadNone), false);
        let (zero, umin) = (k.m.i32(0), k.m.i32(40));
        let x = k.m.call(b, input, vec![zero, zero]);
        let (low, add) = (k.m.i32(0xFF_FFFF), k.m.i32(0xFF00_0001));
        let t = k.m.bin(b, Bin::And, x, low);
        let t = k.m.bin(b, Bin::Add, t, add);
        let u = k.m.call(b, k.pure, vec![umin, t, low]);
        k.m.call(b, k.writes, vec![zero, u]);
        k.m.terminate(b, Term::Ret);
        k.m
    }

    #[test]
    fn the_clamp_of_a_sum_that_can_overflow_stays() {
        let inputs: Vec<Vec<u32>> = [0u32, 5, 0xFF_FFFE, 0xFF_FFFF, 0x1234_5678].iter().map(|&x| vec![x]).collect();
        witness(overflowing_sum, 1, BREAK_ADD, &inputs);
    }

    fn counting_loop() -> Module {
        let mut k = kit_with(true);
        let entry = k.b;
        let i32t = k.m.int(32);
        let fty = k.m.func_ty(i32t, vec![i32t, i32t]);
        let input = k.m.function("dx.op.loadInput.i32", fty, Some(Attr::ReadNone), false);
        let (zero, one, umin, top) = (k.m.i32(0), k.m.i32(1), k.m.i32(40), k.m.i32(255));
        let n = k.m.call(entry, input, vec![zero, zero]);
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(entry, Term::Br(head));
        let i = k.m.phi(head, i32t);
        let next = k.m.bin(head, Bin::Add, i, one);
        k.m.set_phi(i, vec![(zero, entry), (next, head)]);
        let more = k.m.cmp(head, pred::IULT, next, n);
        k.m.terminate(head, Term::CondBr(more, head, exit));
        let u = k.m.call(exit, k.pure, vec![umin, next, top]);
        k.m.call(exit, k.writes, vec![zero, u]);
        k.m.terminate(exit, Term::Ret);
        k.m
    }

    #[test]
    fn the_clamp_of_a_count_a_loop_joins_stays() {
        let inputs: Vec<Vec<u32>> = [0u32, 1, 2, 255, 256, 300, 1000].iter().map(|&x| vec![x]).collect();
        witness(counting_loop, 1, BREAK_JOIN, &inputs);
    }

    #[test]
    fn bounds_leave_what_random_programs_store() {
        let mut gone = (0usize, 0usize);
        for seed in 1..=600u64 {
            let inputs = inputs_of(seed);
            let plain = random_bounds_program(seed);
            let expected: Vec<_> = inputs.iter().map(|i| run(&plain, i)).collect();
            for passes in [BOUNDS, BOUNDS | DEAD, FOLD | BOUNDS, ALL] {
                let mut m = random_bounds_program(seed);
                m.optimise(passes);
                for (i, want) in inputs.iter().zip(&expected) {
                    assert_eq!(&run(&m, i), want, "seed {seed}, passes {passes}");
                }
                if passes == BOUNDS | DEAD {
                    let mut without = random_bounds_program(seed);
                    without.optimise(DEAD);
                    let (a, b) = (clamps(&without), clamps(&m));
                    gone.0 += a.0 - b.0;
                    gone.1 += a.1 - b.1;
                }
                m.write();
            }
        }
        assert!(gone.0 > 100 && gone.1 > 100, "{gone:?} clamps and masks taken out");
        eprintln!("BOUNDS-FUZZ {} clamps and {} masks taken out over 600 seeds", gone.0, gone.1);
    }
}
