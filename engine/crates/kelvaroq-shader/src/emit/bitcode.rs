// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

pub(super) mod interp;
#[cfg(test)]
mod interp_tests;
pub(super) mod lds_cas;
#[cfg(test)]
mod lds_cas_tests;
mod amd;
pub mod opt;
pub(super) mod pairs;
mod pressure;
pub(crate) mod sig_ids;
#[cfg(test)]
pub(super) mod simt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Ty(u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TypeDef {
    Void,
    Int(u32),
    Float,
    Double,
    Ptr(Ty, u32),
    Struct(Option<String>, Vec<Ty>),
    Array(u32, Ty),
    Func(Ty, Vec<Ty>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum V {
    Global(u32),
    Func(u32),
    Const(u32),
    Inst(u32),
}

#[derive(Clone)]
struct Global {
    name: String,
    ty: Ty,
    ptr: Ty,
    space: u32,
    init: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Const {
    Int(i64),
    Float(u32),
    Undef,
    Aggregate(Vec<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bin {
    Add = 0,
    Sub = 1,
    Mul = 2,
    UDiv = 3,
    SDiv = 4,
    URem = 5,
    Shl = 7,
    LShr = 8,
    AShr = 9,
    And = 10,
    Or = 11,
    Xor = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rmw {
    Xchg = 0,
    Add = 1,
    Sub = 2,
    And = 3,
    Or = 5,
    Xor = 6,
    Max = 7,
    Min = 8,
    UMax = 9,
    UMin = 10,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cast {
    Trunc = 0,
    ZExt = 1,
    SExt = 2,
    FpToUi = 3,
    FpToSi = 4,
    UiToFp = 5,
    SiToFp = 6,
    Bitcast = 11,
}

pub(crate) mod pred {
    #[allow(dead_code)]
    pub const FALSE: u8 = 0;
    pub const OEQ: u8 = 1;
    pub const OGT: u8 = 2;
    pub const OGE: u8 = 3;
    pub const OLT: u8 = 4;
    pub const OLE: u8 = 5;
    #[allow(dead_code)]
    pub const ONE: u8 = 6;
    pub const ORD: u8 = 7;
    pub const UNO: u8 = 8;
    pub const UEQ: u8 = 9;
    pub const UGT: u8 = 10;
    pub const UGE: u8 = 11;
    pub const ULT: u8 = 12;
    pub const ULE: u8 = 13;
    pub const UNE: u8 = 14;
    #[allow(dead_code)]
    pub const TRUE: u8 = 15;
    pub const EQ: u8 = 32;
    pub const NE: u8 = 33;
    pub const IUGT: u8 = 34;
    pub const IUGE: u8 = 35;
    pub const IULT: u8 = 36;
    pub const IULE: u8 = 37;
    pub const SGT: u8 = 38;
    pub const SGE: u8 = 39;
    pub const SLT: u8 = 40;
    pub const SLE: u8 = 41;
}

#[derive(Debug, Clone)]
enum Op {
    Bin(Bin, V, V),
    Cast(Cast, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
    Phi(Vec<(V, usize)>),
    Gep(Ty, V, Vec<V>),
    Load(V),
    Store(V, V),
    AtomicRmw(Rmw, V, V),
    CmpXchg(V, V, V),
}

#[derive(Debug, Clone)]
struct Inst {
    ty: Ty,
    op: Op,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Term {
    Br(usize),
    CondBr(V, usize, usize),
    Ret,
}

#[derive(Debug, Clone, Default)]
struct Block {
    phis: Vec<u32>,
    body: Vec<u32>,
    term: Option<Term>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attr {
    ReadNone = 1,
    NoUnwind = 2,
    ReadOnly = 3,
    NoDuplicate = 4,
    Ftz = 5,
}

#[derive(Clone)]
struct Func {
    name: String,
    ty: Ty,
    attr: Option<Attr>,
    body: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Md(u32);

#[derive(Clone)]
enum MdDef {
    Str(String),
    Value(Ty, V),
    Node(Vec<Option<Md>>),
}

#[derive(Clone, Default)]
pub(crate) struct Module {
    types: Vec<TypeDef>,
    type_ids: HashMap<TypeDef, u32>,
    consts: Vec<(Ty, Const)>,
    const_ids: HashMap<(Ty, Const), u32>,
    globals: Vec<Global>,
    funcs: Vec<Func>,
    func_ids: HashMap<String, u32>,
    insts: Vec<Inst>,
    blocks: Vec<Block>,
    mds: Vec<MdDef>,
    named: Vec<(String, Vec<Md>)>,
}

impl Module {
    fn ty(&mut self, def: TypeDef) -> Ty {
        if let Some(&t) = self.type_ids.get(&def) {
            return Ty(t);
        }
        let t = self.types.len() as u32;
        self.types.push(def.clone());
        self.type_ids.insert(def, t);
        Ty(t)
    }

    pub fn void(&mut self) -> Ty {
        self.ty(TypeDef::Void)
    }
    pub fn int(&mut self, bits: u32) -> Ty {
        self.ty(TypeDef::Int(bits))
    }
    pub fn float(&mut self) -> Ty {
        self.ty(TypeDef::Float)
    }
    pub fn double(&mut self) -> Ty {
        self.ty(TypeDef::Double)
    }
    pub fn ptr(&mut self, to: Ty) -> Ty {
        self.ty(TypeDef::Ptr(to, 0))
    }
    pub fn ptr_in(&mut self, to: Ty, space: u32) -> Ty {
        self.ty(TypeDef::Ptr(to, space))
    }
    pub fn array(&mut self, n: u32, of: Ty) -> Ty {
        self.ty(TypeDef::Array(n, of))
    }
    pub fn named_struct(&mut self, name: &str, fields: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Struct(Some(name.into()), fields))
    }
    pub fn func_ty(&mut self, ret: Ty, params: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Func(ret, params))
    }

    fn is_void(&self, t: Ty) -> bool {
        self.types[t.0 as usize] == TypeDef::Void
    }

    fn constant(&mut self, ty: Ty, c: Const) -> V {
        if let Some(&i) = self.const_ids.get(&(ty, c.clone())) {
            return V::Const(i);
        }
        let i = self.consts.len() as u32;
        self.consts.push((ty, c.clone()));
        self.const_ids.insert((ty, c), i);
        V::Const(i)
    }

    pub fn int_const(&mut self, ty: Ty, v: i64) -> V {
        self.constant(ty, Const::Int(v))
    }
    pub fn i32(&mut self, v: u32) -> V {
        let t = self.int(32);
        self.int_const(t, i64::from(v as i32))
    }
    pub fn i8(&mut self, v: u8) -> V {
        let t = self.int(8);
        self.int_const(t, i64::from(v as i8))
    }
    pub fn bool(&mut self, v: bool) -> V {
        let t = self.int(1);
        self.int_const(t, -i64::from(v))
    }
    pub fn f32(&mut self, bits: u32) -> V {
        let t = self.float();
        self.constant(t, Const::Float(bits))
    }
    pub fn undef(&mut self, ty: Ty) -> V {
        self.constant(ty, Const::Undef)
    }
    pub fn aggregate(&mut self, ty: Ty, fields: &[V]) -> V {
        let ids = fields
            .iter()
            .map(|f| match f {
                V::Const(i) => *i,
                _ => panic!("aggregate of a non-constant"),
            })
            .collect();
        self.constant(ty, Const::Aggregate(ids))
    }

    pub fn int_value(&self, v: V) -> Option<i64> {
        match v {
            V::Const(i) => match self.consts[i as usize].1 {
                Const::Int(x) => Some(x),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn float_bits(&self, v: V) -> Option<u32> {
        match v {
            V::Const(i) => match self.consts[i as usize].1 {
                Const::Float(x) => Some(x),
                _ => None,
            },
            V::Inst(i) => {
                let inst = &self.insts[i as usize];
                match inst.op {
                    Op::Cast(Cast::Bitcast, x) if matches!(self.types[inst.ty.0 as usize], TypeDef::Float) => {
                        self.int_value(x).map(|k| k as u32)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub fn same_float(&self, a: V, b: V) -> bool {
        let source = |v: V| match v {
            V::Inst(i) => match self.insts[i as usize].op {
                Op::Cast(Cast::Bitcast, x) => Some(x),
                _ => None,
            },
            _ => None,
        };
        a == b || source(a).is_some_and(|x| source(b) == Some(x))
    }

    pub fn call_of(&self, v: V) -> Option<(&str, &[V])> {
        let V::Inst(i) = v else { return None };
        match &self.insts.get(i as usize)?.op {
            Op::Call(f, args) => Some((self.funcs[*f as usize].name.as_str(), args.as_slice())),
            _ => None,
        }
    }

    pub fn block_calls(&self, block: usize, code: i64) -> bool {
        self.blocks.get(block).is_some_and(|b| {
            b.body.iter().any(|&i| {
                matches!(&self.insts[i as usize].op, Op::Call(_, args) if args.first().and_then(|&a| self.int_value(a)) == Some(code))
            })
        })
    }

    pub fn replace_const(&mut self, old: V, new: V) {
        if let (V::Const(o), V::Const(n)) = (old, new) {
            self.consts[o as usize] = self.consts[n as usize].clone();
        }
    }

    #[cfg(test)]
    pub(crate) fn has_attr(&self, attr: Attr) -> bool {
        self.funcs.iter().any(|f| f.attr == Some(attr))
    }

    pub fn set_attr(&mut self, f: V, attr: Option<Attr>) {
        if let V::Func(i) = f {
            self.funcs[i as usize].attr = attr;
        }
    }

    pub fn function(&mut self, name: &str, ty: Ty, attr: Option<Attr>, body: bool) -> V {
        if let Some(&i) = self.func_ids.get(name) {
            return V::Func(i);
        }
        let i = self.funcs.len() as u32;
        self.funcs.push(Func {
            name: name.into(),
            ty,
            attr,
            body,
        });
        self.func_ids.insert(name.into(), i);
        V::Func(i)
    }

    pub fn global(&mut self, name: &str, ty: Ty, space: u32) -> V {
        let ptr = self.ptr_in(ty, space);
        self.globals.push(Global {
            name: name.into(),
            ty,
            ptr,
            space,
            init: None,
        });
        V::Global(self.globals.len() as u32 - 1)
    }

    pub fn constant_global(&mut self, name: &str, init: V) -> V {
        let V::Const(i) = init else {
            panic!("a global initialised with a non-constant")
        };
        let ty = self.consts[i as usize].0;
        let g = self.global(name, ty, 0);
        if let V::Global(n) = g {
            self.globals[n as usize].init = Some(i);
        }
        g
    }

    pub fn new_block(&mut self) -> usize {
        self.blocks.push(Block::default());
        self.blocks.len() - 1
    }

    pub fn type_of(&self, v: V) -> Ty {
        match v {
            V::Global(i) => self.globals[i as usize].ptr,
            V::Const(i) => self.consts[i as usize].0,
            V::Inst(i) => self.insts[i as usize].ty,
            V::Func(i) => {
                let t = self.funcs[i as usize].ty;
                *self
                    .type_ids
                    .get(&TypeDef::Ptr(t, 0))
                    .map(|t| Ty(*t))
                    .as_ref()
                    .expect("function pointer type")
            }
        }
    }

    fn push(&mut self, block: usize, ty: Ty, op: Op) -> V {
        let i = self.insts.len() as u32;
        self.insts.push(Inst { ty, op });
        self.blocks[block].body.push(i);
        V::Inst(i)
    }

    pub fn bin(&mut self, block: usize, op: Bin, a: V, b: V) -> V {
        let ty = self.type_of(a);
        self.push(block, ty, Op::Bin(op, a, b))
    }
    pub fn cast(&mut self, block: usize, op: Cast, v: V, to: Ty) -> V {
        self.push(block, to, Op::Cast(op, v))
    }
    pub fn cmp(&mut self, block: usize, pred: u8, a: V, b: V) -> V {
        let t = self.int(1);
        self.push(block, t, Op::Cmp(pred, a, b))
    }
    pub fn select(&mut self, block: usize, c: V, t: V, f: V) -> V {
        let ty = self.type_of(t);
        self.push(block, ty, Op::Select(c, t, f))
    }
    pub fn extract(&mut self, block: usize, agg: V, index: u32) -> V {
        let ty = match &self.types[self.type_of(agg).0 as usize] {
            TypeDef::Struct(_, f) => f[index as usize],
            TypeDef::Array(_, t) => *t,
            t => panic!("extractvalue from {t:?}"),
        };
        self.push(block, ty, Op::Extract(agg, index))
    }
    pub fn call(&mut self, block: usize, f: V, args: Vec<V>) -> V {
        let V::Func(i) = f else {
            panic!("call of a non-function")
        };
        let TypeDef::Func(ret, _) = self.types[self.funcs[i as usize].ty.0 as usize] else {
            unreachable!()
        };
        self.push(block, ret, Op::Call(i, args))
    }
    pub fn phi(&mut self, block: usize, ty: Ty) -> V {
        let i = self.insts.len() as u32;
        self.insts.push(Inst {
            ty,
            op: Op::Phi(Vec::new()),
        });
        self.blocks[block].phis.push(i);
        V::Inst(i)
    }
    pub fn element(&mut self, block: usize, ptr: V, index: V) -> V {
        let TypeDef::Ptr(arr, space) = self.types[self.type_of(ptr).0 as usize] else {
            panic!("element of a non-pointer")
        };
        let TypeDef::Array(_, elem) = self.types[arr.0 as usize] else {
            panic!("element of a non-array")
        };
        let ty = self.ptr_in(elem, space);
        let zero = self.i32(0);
        self.push(block, ty, Op::Gep(arr, ptr, vec![zero, index]))
    }
    pub fn load(&mut self, block: usize, ptr: V) -> V {
        let TypeDef::Ptr(ty, _) = self.types[self.type_of(ptr).0 as usize] else {
            panic!("load from a non-pointer")
        };
        self.push(block, ty, Op::Load(ptr))
    }
    pub fn store(&mut self, block: usize, ptr: V, value: V) {
        let void = self.void();
        self.push(block, void, Op::Store(ptr, value));
    }
    pub fn atomic(&mut self, block: usize, op: Rmw, ptr: V, value: V) -> V {
        let ty = self.type_of(value);
        self.push(block, ty, Op::AtomicRmw(op, ptr, value))
    }
    pub fn cmpxchg(&mut self, block: usize, ptr: V, expected: V, new: V) -> V {
        let (i32t, i1) = (self.type_of(new), self.int(1));
        let pair = self.ty(TypeDef::Struct(None, vec![i32t, i1]));
        let r = self.push(block, pair, Op::CmpXchg(ptr, expected, new));
        self.extract(block, r, 0)
    }

    pub fn set_phi(&mut self, phi: V, incoming: Vec<(V, usize)>) {
        let V::Inst(i) = phi else { panic!() };
        self.insts[i as usize].op = Op::Phi(incoming);
    }
    pub fn terminate(&mut self, block: usize, t: Term) {
        self.blocks[block].term = Some(t);
    }

    pub fn term(&self, block: usize) -> Option<Term> {
        self.blocks[block].term
    }

    #[cfg(test)]
    pub(crate) fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub(crate) fn reached_avoiding(&self, avoid: usize) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if avoid == 0 || self.blocks.is_empty() {
            return seen;
        }
        seen[0] = true;
        let mut work = vec![0usize];
        while let Some(b) = work.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if s != avoid && !seen[s] {
                    seen[s] = true;
                    work.push(s);
                }
            }
        }
        seen
    }

    pub fn md_str(&mut self, s: &str) -> Md {
        self.mds.push(MdDef::Str(s.into()));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn md_value(&mut self, v: V) -> Md {
        let ty = self.type_of(v);
        self.mds.push(MdDef::Value(ty, v));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn md_node(&mut self, ops: Vec<Option<Md>>) -> Md {
        self.mds.push(MdDef::Node(ops));
        Md(self.mds.len() as u32 - 1)
    }
    pub fn named_md(&mut self, name: &str, nodes: Vec<Md>) {
        self.named.push((name.into(), nodes));
    }

    fn live(&self) -> Vec<bool> {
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
        for b in &self.blocks {
            for &i in &b.body {
                mark(&mut live, &mut work, V::Inst(i));
            }
            if let Some(Term::CondBr(c, ..)) = b.term {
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

    pub fn join_edges(&mut self) -> usize {
        let (rpo, mut preds, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        let header: Vec<bool> = (0..self.blocks.len())
            .map(|b| preds[b].iter().any(|&q| dominates(b, q)))
            .collect();
        let mut out = 0;
        for &e in rpo.iter().skip(1) {
            let blk = &self.blocks[e];
            let Some(Term::Br(to)) = blk.term else { continue };
            if to == e || header[to] || !blk.phis.is_empty() || !blk.body.is_empty() {
                continue;
            }
            let &[from] = &preds[e][..] else { continue };
            if successors(self.blocks[from].term).contains(&to) {
                continue;
            }
            let via = |b: usize| if b == e { to } else { b };
            self.blocks[from].term = match self.blocks[from].term {
                Some(Term::Br(b)) => Some(Term::Br(via(b))),
                Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(c, via(t), via(f))),
                other => other,
            };
            for &i in &self.blocks[to].phis {
                if let Op::Phi(incoming) = &mut self.insts[i as usize].op {
                    for x in incoming.iter_mut().filter(|x| x.1 == e) {
                        x.1 = from;
                    }
                }
            }
            for q in preds[to].iter_mut().filter(|q| **q == e) {
                *q = from;
            }
            preds[e].clear();
            out += 1;
        }
        out
    }

    #[cfg(test)]
    pub(crate) fn loop_exit_blocks(&self) -> Vec<(usize, usize)> {
        let (rpo, preds, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        let mut out = Vec::new();
        for &h in &rpo {
            let latches: Vec<usize> = preds[h].iter().copied().filter(|&q| dominates(h, q)).collect();
            if latches.is_empty() {
                continue;
            }
            let mut body = vec![false; self.blocks.len()];
            body[h] = true;
            let mut work = latches;
            while let Some(b) = work.pop() {
                if !body[b] {
                    body[b] = true;
                    work.extend(preds[b].iter().copied());
                }
            }
            let mut exits: Vec<usize> = (0..self.blocks.len())
                .filter(|&b| body[b])
                .flat_map(|b| successors(self.blocks[b].term).to_vec())
                .filter(|&s| !body[s])
                .collect();
            exits.sort_unstable();
            exits.dedup();
            out.push((h, exits.len()));
        }
        out
    }

    #[cfg(test)]
    pub(crate) fn blocks_reached(&self) -> usize {
        self.analyze().0.len()
    }

    #[cfg(test)]
    pub(crate) fn returns(&self) -> usize {
        self.analyze().0.into_iter().filter(|&b| matches!(self.blocks[b].term, Some(Term::Ret))).count()
    }

    #[cfg(test)]
    pub(crate) fn int_compares(&self, bits: u32) -> usize {
        let wide = |v: V| self.types[self.type_of(v).0 as usize] == TypeDef::Int(bits);
        self.analyze()
            .0
            .into_iter()
            .flat_map(|b| self.blocks[b].body.iter())
            .filter(|&&i| matches!(self.insts[i as usize].op, Op::Cmp(_, a, _) if wide(a)))
            .count()
    }

    #[cfg(test)]
    pub(crate) fn phi_blocks(&self, v: V) -> Vec<usize> {
        match v {
            V::Inst(i) => match &self.insts[i as usize].op {
                Op::Phi(incoming) => incoming.iter().map(|x| x.1).collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    pub fn single_latches(&mut self) {
        self.split_shared_latches();
        self.unify_latches();
    }

    fn split_shared_latches(&mut self) {
        let (rpo, _, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        for u in rpo {
            let Some(Term::CondBr(c, t, f)) = self.blocks[u].term else { continue };
            if t == f || !dominates(t, u) || !dominates(f, u) {
                continue;
            }
            let outer_is_t = dominates(t, f);
            let outer = if outer_is_t { t } else { f };
            let latch = self.new_block();
            self.terminate(latch, Term::Br(outer));
            for p in self.blocks[outer].phis.clone() {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    for x in inc.iter_mut().filter(|x| x.1 == u) {
                        x.1 = latch;
                    }
                }
            }
            self.blocks[u].term = Some(if outer_is_t {
                Term::CondBr(c, latch, f)
            } else {
                Term::CondBr(c, t, latch)
            });
        }
    }

    fn unify_latches(&mut self) {
        let (rpo, preds, idom) = self.analyze();
        let dominates = |a: usize, mut b: usize| loop {
            if a == b {
                return true;
            }
            if b == 0 || idom[b] == usize::MAX {
                return false;
            }
            b = idom[b];
        };
        for &h in &rpo {
            let mut back: Vec<usize> = preds[h].iter().copied().filter(|&u| dominates(h, u)).collect();
            back.sort_unstable();
            back.dedup();
            if back.len() < 2 {
                continue;
            }
            let latch = self.new_block();
            self.terminate(latch, Term::Br(h));
            for p in self.blocks[h].phis.clone() {
                let ty = self.insts[p as usize].ty;
                let Op::Phi(incoming) = self.insts[p as usize].op.clone() else { continue };
                let (round, mut kept): (Vec<_>, Vec<_>) = incoming.into_iter().partition(|x| back.contains(&x.1));
                let Some(&(first, _)) = round.first() else { continue };
                let v = if round.iter().all(|x| x.0 == first) {
                    first
                } else {
                    let q = self.phi(latch, ty);
                    self.set_phi(q, round);
                    q
                };
                kept.push((v, latch));
                self.set_phi(V::Inst(p), kept);
            }
            let to = |b: usize| if b == h { latch } else { b };
            for &u in &back {
                self.blocks[u].term = match self.blocks[u].term {
                    Some(Term::Br(t)) => Some(Term::Br(to(t))),
                    Some(Term::CondBr(c, t, f)) => Some(Term::CondBr(c, to(t), to(f))),
                    other => other,
                };
            }
        }
    }

    fn analyze(&self) -> (Vec<usize>, Vec<Vec<usize>>, Vec<usize>) {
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
        let rpo = post;
        let mut order = vec![usize::MAX; n];
        for (i, &b) in rpo.iter().enumerate() {
            order[b] = i;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &rpo {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    new = if new == usize::MAX {
                        p
                    } else {
                        let (mut x, mut y) = (p, new);
                        while x != y {
                            while order[x] > order[y] {
                                x = idom[x];
                            }
                            while order[y] > order[x] {
                                y = idom[y];
                            }
                        }
                        x
                    };
                }
                if new != idom[b] {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        (rpo, preds, idom)
    }

    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bytes(b"BC\xC0\xDE");
        w.enter(MODULE_BLOCK, 3);
        w.record(1, &[1]);

        w.enter(PARAMATTR_GROUP_BLOCK, 3);
        for (id, kinds) in [
            (1, &[18u64, 20][..]),
            (2, &[18]),
            (3, &[18, 21]),
            (4, &[12, 18]),
        ] {
            let mut r = vec![id, 0xFFFF_FFFF];
            for &k in kinds {
                r.extend([0, k]);
            }
            w.record(3, &r);
        }
        let ftz = self.funcs.iter().any(|f| f.attr == Some(Attr::Ftz));
        if ftz {
            let mut r = vec![5, 0xFFFF_FFFF, 4];
            r.extend(b"fp32-denorm-mode".iter().map(|&b| u64::from(b)));
            r.push(0);
            r.extend(b"ftz".iter().map(|&b| u64::from(b)));
            r.push(0);
            w.record(3, &r);
        }
        w.exit();
        w.enter(PARAMATTR_BLOCK, 3);
        for id in 1..=(if ftz { 5 } else { 4 }) {
            w.record(2, &[id]);
        }
        w.exit();

        w.enter(TYPE_BLOCK, 4);
        w.record(1, &[self.types.len() as u64]);
        for t in &self.types {
            match t {
                TypeDef::Void => w.record(2, &[]),
                TypeDef::Float => w.record(3, &[]),
                TypeDef::Double => w.record(4, &[]),
                TypeDef::Int(b) => w.record(7, &[u64::from(*b)]),
                TypeDef::Ptr(p, space) => w.record(8, &[u64::from(p.0), u64::from(*space)]),
                TypeDef::Array(n, e) => w.record(11, &[u64::from(*n), u64::from(e.0)]),
                TypeDef::Struct(name, fields) => {
                    let mut r = vec![0];
                    r.extend(fields.iter().map(|f| u64::from(f.0)));
                    match name {
                        Some(n) => {
                            w.record(19, &chars(n));
                            w.record(20, &r);
                        }
                        None => w.record(18, &r),
                    }
                }
                TypeDef::Func(ret, params) => {
                    let mut r = vec![0, u64::from(ret.0)];
                    r.extend(params.iter().map(|p| u64::from(p.0)));
                    w.record(21, &r);
                }
            }
        }
        w.exit();

        w.record(2, &chars("dxil-ms-dx"));
        w.record(
            3,
            &chars(
                "e-m:e-p:32:32-i1:32-i8:32-i16:32-i32:32-i64:64-f16:32-f32:32-f64:64-n8:16:32:64",
            ),
        );
        let first_const = (self.globals.len() + self.funcs.len()) as u64;
        for g in &self.globals {
            let (constant, init, linkage) = match g.init {
                Some(i) => (1, first_const + u64::from(i) + 1, 3),
                None => (0, 0, 0),
            };
            w.record(
                7,
                &[
                    u64::from(g.ty.0),
                    u64::from(g.space) << 2 | 2 | constant,
                    init,
                    linkage,
                    3,
                    0,
                ],
            );
        }
        for f in &self.funcs {
            let attr = f.attr.map_or(0, |a| a as u64);
            w.record(
                8,
                &[
                    u64::from(f.ty.0),
                    0,
                    u64::from(!f.body),
                    0,
                    attr,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
            );
        }

        let globals = self.globals.len() as u32;
        let funcs = globals + self.funcs.len() as u32;
        let const_id = |i: u32| u64::from(funcs + i);
        w.enter(CONSTANTS_BLOCK, 4);
        let mut current = None;
        for (ty, c) in &self.consts {
            if current != Some(*ty) {
                w.record(1, &[u64::from(ty.0)]);
                current = Some(*ty);
            }
            match c {
                Const::Undef => w.record(3, &[]),
                Const::Int(v) => w.record(4, &[signed(*v)]),
                Const::Float(bits) => w.record(6, &[u64::from(*bits)]),
                Const::Aggregate(ids) => {
                    let r: Vec<u64> = ids.iter().map(|&i| const_id(i)).collect();
                    w.record(7, &r);
                }
            }
        }
        w.exit();

        let live = self.live();

        let succs = |b: usize| successors(self.blocks[b].term);
        let mut seen = vec![false; self.blocks.len()];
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
        let mut pos = vec![u64::MAX; self.blocks.len()];
        for (n, &b) in post.iter().enumerate() {
            pos[b] = n as u64;
        }
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for &b in &post {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        let mut fold = vec![None; self.blocks.len()];
        for &b in &post {
            let blk = &self.blocks[b];
            if let (Some(Term::Br(h)), true, [p]) = (
                blk.term,
                blk.phis.is_empty() && blk.body.is_empty(),
                &preds[b][..],
            ) && pos[h] < pos[b]
                && !succs(*p).contains(&h)
                && !succs(*p).iter().any(|&s| s != b && pos[s] <= pos[*p])
            {
                fold[b] = Some((*p, h));
            }
        }
        let layout: Vec<usize> = post.into_iter().filter(|&b| fold[b].is_none()).collect();
        let mut pos = vec![u64::MAX; self.blocks.len()];
        for (n, &b) in layout.iter().enumerate() {
            pos[b] = n as u64;
        }
        let target = |t: usize| fold[t].map_or(pos[t], |(_, h)| pos[h]);
        let from = |b: usize| fold[b].map_or(pos[b], |(p, _)| pos[p]);

        let base = funcs + self.consts.len() as u32;
        let mut ids = vec![u32::MAX; self.insts.len()];
        let mut next = base;
        for b in layout.iter().map(|&b| &self.blocks[b]) {
            for &i in b.phis.iter().filter(|&&i| live[i as usize]).chain(&b.body) {
                if !self.is_void(self.insts[i as usize].ty) {
                    ids[i as usize] = next;
                    next += 1;
                }
            }
        }
        let abs = |v: V| -> u32 {
            match v {
                V::Global(i) => i,
                V::Func(i) => globals + i,
                V::Const(i) => funcs + i,
                V::Inst(i) => {
                    let id = ids[i as usize];
                    assert_ne!(id, u32::MAX, "use of a void value");
                    id
                }
            }
        };

        w.enter(METADATA_BLOCK, 3);
        for m in &self.mds {
            match m {
                MdDef::Str(s) => w.record(1, &chars(s)),
                MdDef::Value(ty, v) => w.record(2, &[u64::from(ty.0), u64::from(abs(*v))]),
                MdDef::Node(ops) => {
                    let r: Vec<u64> = ops
                        .iter()
                        .map(|o| o.map_or(0, |m| u64::from(m.0) + 1))
                        .collect();
                    w.record(3, &r);
                }
            }
        }
        for (name, nodes) in &self.named {
            w.record(4, &chars(name));
            let r: Vec<u64> = nodes.iter().map(|m| u64::from(m.0)).collect();
            w.record(10, &r);
        }
        w.exit();
        w.enter(METADATA_BLOCK, 3);
        for (id, kind) in [
            "dbg",
            "tbaa",
            "prof",
            "fpmath",
            "range",
            "tbaa.struct",
            "invariant.load",
            "alias.scope",
            "noalias",
            "nontemporal",
            "llvm.mem.parallel_loop_access",
            "nonnull",
            "dereferenceable",
            "dereferenceable_or_null",
        ]
        .into_iter()
        .enumerate()
        {
            let mut r = vec![id as u64];
            r.extend(chars(kind));
            w.record(6, &r);
        }
        w.exit();

        w.enter(VALUE_SYMTAB_BLOCK, 4);
        let names = self.globals.iter().map(|g| &g.name);
        for (i, name) in names.chain(self.funcs.iter().map(|f| &f.name)).enumerate() {
            let mut r = vec![i as u64];
            r.extend(chars(name));
            w.record(1, &r);
        }
        w.exit();

        w.enter(FUNCTION_BLOCK, 4);
        w.record(1, &[layout.len() as u64]);
        let mut inst_id = base;
        let mut r: Vec<u64> = Vec::new();
        for b in layout.iter().map(|&b| &self.blocks[b]) {
            for &i in b.phis.iter().filter(|&&i| live[i as usize]).chain(&b.body) {
                let inst = &self.insts[i as usize];
                let rel = |v: V| {
                    let a = abs(v);
                    assert!(a < inst_id, "forward reference outside a phi");
                    u64::from(inst_id - a)
                };
                match &inst.op {
                    Op::Bin(op, a, b) => w.record(2, &[rel(*a), rel(*b), *op as u64]),
                    Op::Cast(op, v) => w.record(3, &[rel(*v), u64::from(inst.ty.0), *op as u64]),
                    Op::Cmp(p, a, b) => w.record(28, &[rel(*a), rel(*b), u64::from(*p)]),
                    Op::Select(c, t, f) => w.record(29, &[rel(*t), rel(*f), rel(*c)]),
                    Op::Extract(a, idx) => w.record(26, &[rel(*a), u64::from(*idx)]),
                    Op::Call(f, args) => {
                        r.clear();
                        r.extend([0, 1 << 15, u64::from(self.funcs[*f as usize].ty.0)]);
                        r.push(rel(V::Func(*f)));
                        r.extend(args.iter().map(|&a| rel(a)));
                        w.record(34, &r);
                    }
                    Op::Phi(incoming) => {
                        r.clear();
                        r.push(u64::from(inst.ty.0));
                        for &(v, b) in incoming {
                            r.push(signed(i64::from(inst_id) - i64::from(abs(v))));
                            r.push(from(b));
                        }
                        w.record(16, &r);
                    }
                    Op::Gep(ty, p, idx) => {
                        r.clear();
                        r.extend([0, u64::from(ty.0), rel(*p)]);
                        r.extend(idx.iter().map(|&i| rel(i)));
                        w.record(43, &r);
                    }
                    Op::Load(p) => w.record(20, &[rel(*p), u64::from(inst.ty.0), 3, 0]),
                    Op::Store(p, v) => w.record(44, &[rel(*p), rel(*v), 3, 0]),
                    Op::AtomicRmw(op, p, v) => {
                        w.record(38, &[rel(*p), rel(*v), *op as u64, 0, 6, 1])
                    }
                    Op::CmpXchg(p, c, n) => {
                        w.record(46, &[rel(*p), rel(*c), rel(*n), 0, 6, 1, 6, 0]);
                    }
                }
                if !self.is_void(inst.ty) {
                    inst_id += 1;
                }
            }
            match b.term.expect("unterminated block") {
                Term::Ret => w.record(10, &[]),
                Term::Br(t) => w.record(11, &[target(t)]),
                Term::CondBr(c, t, f) => {
                    let a = abs(c);
                    assert!(a < inst_id);
                    w.record(11, &[target(t), target(f), u64::from(inst_id - a)]);
                }
            }
        }
        w.exit();
        w.exit();
        w.finish()
    }
}

const MODULE_BLOCK: u64 = 8;
const PARAMATTR_BLOCK: u64 = 9;
const PARAMATTR_GROUP_BLOCK: u64 = 10;
const CONSTANTS_BLOCK: u64 = 11;
const FUNCTION_BLOCK: u64 = 12;
const VALUE_SYMTAB_BLOCK: u64 = 14;
const METADATA_BLOCK: u64 = 15;
const TYPE_BLOCK: u64 = 17;

fn for_each_operand(op: &Op, mut f: impl FnMut(V)) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            f(*a);
            f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            f(*a);
            f(*b);
            f(*c);
        }
        Op::Call(_, args) => args.iter().copied().for_each(f),
        Op::Phi(inc) => inc.iter().for_each(|x| f(x.0)),
        Op::Gep(_, p, idx) => {
            f(*p);
            idx.iter().copied().for_each(f);
        }
    }
}

fn map_operands(op: &mut Op, mut f: impl FnMut(&mut V)) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            f(a);
            f(b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => f(v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            f(a);
            f(b);
            f(c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(f),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| f(&mut x.0)),
        Op::Gep(_, p, idx) => {
            f(p);
            idx.iter_mut().for_each(f);
        }
    }
}

struct Succs {
    to: [usize; 2],
    len: usize,
}

impl std::ops::Deref for Succs {
    type Target = [usize];
    fn deref(&self) -> &[usize] {
        &self.to[..self.len]
    }
}

fn successors(term: Option<Term>) -> Succs {
    match term {
        Some(Term::Br(t)) => Succs { to: [t, 0], len: 1 },
        Some(Term::CondBr(_, t, f)) => Succs { to: [t, f], len: 2 },
        _ => Succs { to: [0, 0], len: 0 },
    }
}

fn chars(s: &str) -> Vec<u64> {
    s.bytes().map(u64::from).collect()
}

fn signed(v: i64) -> u64 {
    if v >= 0 {
        (v as u64) << 1
    } else {
        (v.unsigned_abs() << 1) | 1
    }
}

#[derive(Default)]
struct Writer {
    words: Vec<u32>,
    cur: u64,
    bits: u32,
    stack: Vec<(u32, usize)>,
}

impl Writer {
    fn width(&self) -> u32 {
        self.stack.last().map_or(2, |b| b.0)
    }

    fn emit(&mut self, v: u64, width: u32) {
        debug_assert!(width == 64 || v >> width == 0);
        self.cur |= v << self.bits;
        self.bits += width;
        while self.bits >= 32 {
            self.words.push(self.cur as u32);
            self.cur >>= 32;
            self.bits -= 32;
        }
    }

    fn vbr(&mut self, mut v: u64, width: u32) {
        let hi = 1u64 << (width - 1);
        while v >= hi {
            self.emit(v & (hi - 1) | hi, width);
            v >>= width - 1;
        }
        self.emit(v, width);
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.words.push(self.cur as u32);
            self.cur = 0;
            self.bits = 0;
        }
    }

    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.emit(u64::from(x), 8);
        }
    }

    fn enter(&mut self, id: u64, width: u32) {
        self.emit(1, self.width());
        self.vbr(id, 8);
        self.vbr(u64::from(width), 4);
        self.align();
        self.words.push(0);
        self.stack.push((width, self.words.len()));
    }

    fn exit(&mut self) {
        self.emit(0, self.width());
        self.align();
        let (_, start) = self.stack.pop().expect("open block");
        self.words[start - 1] = (self.words.len() - start) as u32;
    }

    fn record(&mut self, code: u64, ops: &[u64]) {
        self.emit(3, self.width());
        self.vbr(code, 6);
        self.vbr(ops.len() as u64, 6);
        for &o in ops {
            self.vbr(o, 6);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vbr_and_blocks() {
        let mut w = Writer::default();
        w.vbr(5, 6);
        w.vbr(100, 6);
        assert_eq!(w.cur, 5 | (0b10_0100 << 6) | (3 << 12));
        let mut w = Writer::default();
        w.enter(8, 3);
        w.record(1, &[1]);
        w.exit();
        let bytes = w.finish();
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 1);
        assert_eq!(signed(-3), 7);
        assert_eq!(signed(2), 4);
    }

    fn synthetic(regs: usize, stages: usize, read: usize) -> Module {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        let f = m.function("dx.op.synthetic", fty, Some(Attr::ReadNone), false);
        let main_ty = m.func_ty(void, vec![]);
        m.function("main", main_ty, None, true);
        let mut b = m.new_block();
        let mut cur: Vec<V> = (0..regs).map(|r| m.i32(r as u32)).collect();
        for s in 0..stages {
            let c = m.cmp(b, pred::EQ, cur[0], cur[s % regs]);
            let (t, e, j) = (m.new_block(), m.new_block(), m.new_block());
            m.terminate(b, Term::CondBr(c, t, e));
            let x = m.call(t, f, vec![cur[s % regs], cur[(s + 1) % regs]]);
            m.terminate(t, Term::Br(j));
            m.terminate(e, Term::Br(j));
            cur = (0..regs)
                .map(|r| {
                    let p = m.phi(j, i32t);
                    let tv = if r == s % regs { x } else { cur[r] };
                    m.set_phi(p, vec![(tv, t), (cur[r], e)]);
                    p
                })
                .collect();
            b = j;
        }
        let (head, body, latch, exit) =
            (m.new_block(), m.new_block(), m.new_block(), m.new_block());
        m.terminate(b, Term::Br(head));
        let phis: Vec<V> = (0..regs).map(|_| m.phi(head, i32t)).collect();
        let one = m.i32(1);
        let stepped: Vec<V> = phis
            .iter()
            .map(|&p| m.bin(body, Bin::Add, p, one))
            .collect();
        let c = m.cmp(body, pred::IULT, stepped[0], cur[0]);
        m.terminate(head, Term::Br(body));
        m.terminate(body, Term::CondBr(c, latch, exit));
        m.terminate(latch, Term::Br(head));
        for r in 0..regs {
            m.set_phi(phis[r], vec![(cur[r], b), (stepped[r], latch)]);
        }
        let mut acc = stepped[0];
        for &v in &stepped[1..read.max(1)] {
            acc = m.bin(exit, Bin::Add, acc, v);
        }
        let _ = m.call(exit, f, vec![acc, cur[0]]);
        m.terminate(exit, Term::Ret);
        m
    }

    fn fnv(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    fn live_by_passes(m: &Module) -> Vec<bool> {
        let mut live = vec![false; m.insts.len()];
        for b in &m.blocks {
            for &i in &b.body {
                live[i as usize] = true;
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = b.term {
                live[c as usize] = true;
            }
        }
        let mut changed = true;
        while changed {
            changed = false;
            for (i, inst) in m.insts.iter().enumerate() {
                if live[i] {
                    for_each_operand(&inst.op, |v| {
                        if let V::Inst(j) = v
                            && !live[j as usize]
                        {
                            live[j as usize] = true;
                            changed = true;
                        }
                    });
                }
            }
        }
        live
    }

    #[test]
    fn worklist_liveness_matches_passes() {
        for (regs, stages, read) in [(1, 0, 1), (1, 1, 1), (4, 3, 1), (8, 17, 3), (16, 40, 16)] {
            let m = synthetic(regs, stages, read);
            let live = m.live();
            assert_eq!(live, live_by_passes(&m), "{regs} regs x {stages} stages");
        }
    }

    #[test]
    fn unread_phis_are_dropped() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let (entry, join) = (m.new_block(), m.new_block());
        let (a, b) = (m.i32(1), m.i32(2));
        m.terminate(entry, Term::Br(join));
        let read = m.phi(join, i32t);
        let unread = m.phi(join, i32t);
        let cyc_a = m.phi(join, i32t);
        let cyc_b = m.phi(join, i32t);
        m.set_phi(read, vec![(a, entry)]);
        m.set_phi(unread, vec![(b, entry)]);
        m.set_phi(cyc_a, vec![(cyc_b, entry)]);
        m.set_phi(cyc_b, vec![(cyc_a, entry)]);
        let sum = m.bin(join, Bin::Add, read, b);
        m.terminate(join, Term::Ret);
        let ids = |v: V| match v {
            V::Inst(i) => i as usize,
            _ => unreachable!(),
        };
        let live = m.live();
        assert!(live[ids(read)] && live[ids(sum)]);
        assert!(!live[ids(unread)] && !live[ids(cyc_a)] && !live[ids(cyc_b)]);
        assert_eq!(live, live_by_passes(&m));
    }

    #[test]
    fn successors_of_each_terminator() {
        assert!(successors(None).is_empty());
        assert!(successors(Some(Term::Ret)).is_empty());
        assert_eq!(&*successors(Some(Term::Br(7))), &[7]);
        assert_eq!(&*successors(Some(Term::CondBr(V::Const(0), 3, 5))), &[3, 5]);
    }

    #[test]
    fn written_bytes_unchanged() {
        for ((regs, stages, read), len, hash) in [
            ((64, 64, 64), 38_916, 0x9586_730c_f953_4a45),
            ((128, 256, 32), 295_952, 0x89e5_de2d_64f0_8785),
        ] {
            let bytes = synthetic(regs, stages, read).write();
            assert_eq!((bytes.len(), fnv(&bytes)), (len, hash), "{regs}x{stages}");
        }
    }

    #[test]
    #[ignore = "benchmark: cargo test --release -p kelvaroq-shader bitcode -- --ignored --nocapture"]
    fn bench_write() {
        for (regs, stages, read) in [(64, 64, 64), (128, 256, 32), (256, 512, 256)] {
            let m = synthetic(regs, stages, read);
            let bytes = m.write();
            let runs = 5;
            let t = std::time::Instant::now();
            for _ in 0..runs {
                std::hint::black_box(m.write());
            }
            let per = t.elapsed() / runs;
            println!(
                "write {regs} regs x {stages} stages ({} insts): {per:?}, {} bytes, fnv {:#018x}",
                m.insts.len(),
                bytes.len(),
                fnv(&bytes)
            );
        }
    }
}
