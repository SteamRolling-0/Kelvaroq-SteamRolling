// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

mod bitstream;
pub(super) mod interp;
#[cfg(test)]
mod interp_tests;
pub(super) mod lds_cas;
#[cfg(test)]
mod lds_cas_tests;
pub mod opt;
pub(super) mod pairs;
mod pressure;
pub(crate) mod sig_ids;
#[cfg(test)]
pub(super) mod simt;
mod writer;

type InstId = u32;
type ConstId = u32;
type FuncId = u32;
type GlobalId = u32;
type MdId = u32;
type BlockId = usize;
type Width = u32;
type AddressSpace = u32;
type Length = u32;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub(crate) struct Ty(u32);

#[derive(Clone, Eq, PartialEq, Hash, Debug)]
enum TypeDef {
    Void,
    Float,
    Double,
    Int(Width),
    Ptr(Ty, AddressSpace),
    Array(Length, Ty),
    Struct(Option<String>, Vec<Ty>),
    Func(Ty, Vec<Ty>),
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Debug)]
pub(crate) enum V {
    Global(GlobalId),
    Func(FuncId),
    Const(ConstId),
    Inst(InstId),
}

#[derive(Clone, Debug)]
struct Global {
    name: String,
    ty: Ty,
    ptr: Ty,
    space: AddressSpace,
    init: Option<ConstId>,
}

#[derive(Clone, Eq, PartialEq, Hash, Debug)]
enum Const {
    Int(i64),
    Float(u32),
    Undef,
    Aggregate(Vec<ConstId>),
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(crate) enum Bin {
    Add,
    Sub,
    Mul,
    UDiv,
    SDiv,
    URem,
    Shl,
    LShr,
    AShr,
    And,
    Or,
    Xor,
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(crate) enum Rmw {
    Xchg,
    Add,
    Sub,
    And,
    Or,
    Xor,
    Max,
    Min,
    UMax,
    UMin,
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(crate) enum Cast {
    Trunc,
    ZExt,
    SExt,
    FpToUi,
    FpToSi,
    UiToFp,
    SiToFp,
    Bitcast,
}

pub(crate) mod pred {
    pub type Code = u8;

    #[allow(dead_code, reason = "part of the numbering; never emitted")]
    pub const FALSE: Code = 0;
    pub const OEQ: Code = 1;
    pub const OGT: Code = 2;
    pub const OGE: Code = 3;
    pub const OLT: Code = 4;
    pub const OLE: Code = 5;
    #[allow(dead_code, reason = "part of the numbering; never emitted")]
    pub const ONE: Code = 6;
    pub const ORD: Code = 7;
    pub const UNO: Code = 8;
    pub const UEQ: Code = 9;
    pub const UGT: Code = 10;
    pub const UGE: Code = 11;
    pub const ULT: Code = 12;
    pub const ULE: Code = 13;
    pub const UNE: Code = 14;
    #[allow(dead_code, reason = "part of the numbering; never emitted")]
    pub const TRUE: Code = 15;
    pub const EQ: Code = 32;
    pub const NE: Code = 33;
    pub const IUGT: Code = 34;
    pub const IUGE: Code = 35;
    pub const IULT: Code = 36;
    pub const IULE: Code = 37;
    pub const SGT: Code = 38;
    pub const SGE: Code = 39;
    pub const SLT: Code = 40;
    pub const SLE: Code = 41;
}

#[derive(Clone, Debug)]
enum Op {
    Bin(Bin, V, V),
    Cast(Cast, V),
    Cmp(pred::Code, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(FuncId, Vec<V>),
    Phi(Vec<(V, BlockId)>),
    Gep(Ty, V, Vec<V>),
    Load(V),
    Store(V, V),
    AtomicRmw(Rmw, V, V),
    CmpXchg(V, V, V),
}

#[derive(Clone, Debug)]
struct Inst {
    ty: Ty,
    op: Op,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Term {
    Br(BlockId),
    CondBr(V, BlockId, BlockId),
    Ret,
}

#[derive(Clone, Default, Debug)]
struct Block {
    phis: Vec<InstId>,
    body: Vec<InstId>,
    term: Option<Term>,
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(crate) enum Attr {
    ReadNone,
    NoUnwind,
    ReadOnly,
    NoDuplicate,
    Ftz,
}

#[derive(Clone, Debug)]
struct Func {
    name: String,
    ty: Ty,
    attr: Option<Attr>,
    body: bool,
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub(crate) struct Md(MdId);

#[derive(Clone, Debug)]
enum MdDef {
    Str(String),
    Value(Ty, V),
    Node(Vec<Option<Md>>),
}

#[derive(Clone, Default)]
struct Interned {
    types: HashMap<TypeDef, Ty>,
    consts: HashMap<(Ty, Const), ConstId>,
}

#[derive(Clone, Default)]
pub(crate) struct Module {
    types: Vec<TypeDef>,
    consts: Vec<(Ty, Const)>,
    globals: Vec<Global>,
    funcs: Vec<Func>,
    func_ids: HashMap<String, FuncId>,
    insts: Vec<Inst>,
    blocks: Vec<Block>,
    mds: Vec<MdDef>,
    named: Vec<(String, Vec<Md>)>,
    interned: Interned,
}

fn next_id<T>(table: &[T]) -> u32 {
    u32::try_from(table.len()).expect("a module table under 2^32 entries")
}

impl Module {
    fn ty(&mut self, def: TypeDef) -> Ty {
        if let Some(&known) = self.interned.types.get(&def) {
            return known;
        }
        let made = Ty(next_id(&self.types));
        self.types.push(def.clone());
        self.interned.types.insert(def, made);
        made
    }

    fn def(&self, t: Ty) -> &TypeDef {
        &self.types[t.0 as usize]
    }

    fn is_void(&self, t: Ty) -> bool {
        matches!(self.def(t), TypeDef::Void)
    }

    fn intern(&mut self, ty: Ty, c: Const) -> V {
        let key = (ty, c);
        if let Some(&known) = self.interned.consts.get(&key) {
            return V::Const(known);
        }
        let made = next_id(&self.consts);
        self.consts.push(key.clone());
        self.interned.consts.insert(key, made);
        V::Const(made)
    }

    pub fn type_of(&self, v: V) -> Ty {
        match v {
            V::Inst(i) => self.insts[i as usize].ty,
            V::Const(c) => self.consts[c as usize].0,
            V::Global(g) => self.globals[g as usize].ptr,
            V::Func(f) => {
                let pointer = TypeDef::Ptr(self.funcs[f as usize].ty, 0);
                match self.interned.types.get(&pointer) {
                    Some(&t) => t,
                    None => panic!("function {f} used as a value before the pointer to its type is made"),
                }
            }
        }
    }

    pub fn int_value(&self, v: V) -> Option<i64> {
        let V::Const(c) = v else { return None };
        match self.consts[c as usize].1 {
            Const::Int(x) => Some(x),
            _ => None,
        }
    }
}

impl Module {
    pub fn float(&mut self) -> Ty {
        self.ty(TypeDef::Float)
    }

    pub fn double(&mut self) -> Ty {
        self.ty(TypeDef::Double)
    }

    pub fn int(&mut self, width: u32) -> Ty {
        self.ty(TypeDef::Int(width))
    }

    pub fn void(&mut self) -> Ty {
        self.ty(TypeDef::Void)
    }

    pub fn ptr_in(&mut self, pointee: Ty, space: u32) -> Ty {
        self.ty(TypeDef::Ptr(pointee, space))
    }

    pub fn ptr(&mut self, pointee: Ty) -> Ty {
        self.ptr_in(pointee, 0)
    }

    pub fn func_ty(&mut self, returns: Ty, takes: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Func(returns, takes))
    }

    pub fn array(&mut self, length: u32, element: Ty) -> Ty {
        self.ty(TypeDef::Array(length, element))
    }

    pub fn named_struct(&mut self, name: &str, fields: Vec<Ty>) -> Ty {
        self.ty(TypeDef::Struct(Some(name.to_owned()), fields))
    }
}

impl Module {
    pub fn i32(&mut self, bits: u32) -> V {
        let t = self.int(32);
        self.intern(t, Const::Int(i64::from(bits as i32)))
    }

    pub fn i8(&mut self, bits: u8) -> V {
        let t = self.int(8);
        self.intern(t, Const::Int(i64::from(bits as i8)))
    }

    pub fn bool(&mut self, on: bool) -> V {
        let t = self.int(1);
        self.intern(t, Const::Int(-i64::from(on)))
    }

    pub fn int_const(&mut self, ty: Ty, value: i64) -> V {
        self.intern(ty, Const::Int(value))
    }

    pub fn f32(&mut self, bits: u32) -> V {
        let t = self.float();
        self.intern(t, Const::Float(bits))
    }

    pub fn undef(&mut self, ty: Ty) -> V {
        self.intern(ty, Const::Undef)
    }

    pub fn aggregate(&mut self, ty: Ty, fields: &[V]) -> V {
        let mut parts = Vec::with_capacity(fields.len());
        for &field in fields {
            let V::Const(c) = field else { panic!("an aggregate field that is no constant: {field:?}") };
            parts.push(c);
        }
        self.intern(ty, Const::Aggregate(parts))
    }
}

impl Module {
    pub fn global(&mut self, name: &str, ty: Ty, space: u32) -> V {
        let ptr = self.ptr_in(ty, space);
        let made = next_id(&self.globals);
        self.globals.push(Global { name: name.to_owned(), ty, ptr, space, init: None });
        V::Global(made)
    }

    pub fn constant_global(&mut self, name: &str, init: V) -> V {
        let V::Const(c) = init else { panic!("a table initialised from a non-constant: {init:?}") };
        let contents = self.consts[c as usize].0;
        let table = self.global(name, contents, 0);
        if let Some(made) = self.globals.last_mut() {
            made.init = Some(c);
        }
        table
    }

    pub fn function(&mut self, name: &str, ty: Ty, attr: Option<Attr>, body: bool) -> V {
        let id = match self.func_ids.get(name) {
            Some(&known) => known,
            None => {
                let made = next_id(&self.funcs);
                self.funcs.push(Func { name: name.to_owned(), ty, attr, body });
                self.func_ids.insert(name.to_owned(), made);
                made
            }
        };
        V::Func(id)
    }
}

impl Module {
    pub fn new_block(&mut self) -> usize {
        let id = self.blocks.len();
        self.blocks.push(Block::default());
        id
    }

    pub fn terminate(&mut self, block: usize, t: Term) {
        self.blocks[block].term = Some(t);
    }

    fn append(&mut self, block: BlockId, ty: Ty, op: Op) -> V {
        let made = next_id(&self.insts);
        self.insts.push(Inst { ty, op });
        self.blocks[block].body.push(made);
        V::Inst(made)
    }

    pub fn bin(&mut self, block: usize, op: Bin, a: V, b: V) -> V {
        let result = self.type_of(a);
        self.append(block, result, Op::Bin(op, a, b))
    }

    pub fn cast(&mut self, block: usize, op: Cast, value: V, to: Ty) -> V {
        self.append(block, to, Op::Cast(op, value))
    }

    pub fn cmp(&mut self, block: usize, pred: u8, a: V, b: V) -> V {
        let bit = self.int(1);
        self.append(block, bit, Op::Cmp(pred, a, b))
    }

    pub fn select(&mut self, block: usize, c: V, when_true: V, when_false: V) -> V {
        let result = self.type_of(when_true);
        self.append(block, result, Op::Select(c, when_true, when_false))
    }

    pub fn extract(&mut self, block: usize, agg: V, index: u32) -> V {
        let field = match self.def(self.type_of(agg)) {
            TypeDef::Array(_, element) => *element,
            TypeDef::Struct(_, fields) => fields[index as usize],
            other => panic!("extracting from a {other:?}"),
        };
        self.append(block, field, Op::Extract(agg, index))
    }

    pub fn call(&mut self, block: usize, f: V, args: Vec<V>) -> V {
        let V::Func(callee) = f else { panic!("a call of a non-function: {f:?}") };
        let TypeDef::Func(returns, _) = *self.def(self.funcs[callee as usize].ty) else {
            panic!("function {callee} without a function type")
        };
        self.append(block, returns, Op::Call(callee, args))
    }

    pub fn load(&mut self, block: usize, ptr: V) -> V {
        let TypeDef::Ptr(pointee, _) = *self.def(self.type_of(ptr)) else {
            panic!("a load through a non-pointer: {ptr:?}")
        };
        self.append(block, pointee, Op::Load(ptr))
    }

    pub fn store(&mut self, block: usize, ptr: V, value: V) {
        let nothing = self.void();
        self.append(block, nothing, Op::Store(ptr, value));
    }

    pub fn element(&mut self, block: usize, ptr: V, index: V) -> V {
        let TypeDef::Ptr(array, space) = *self.def(self.type_of(ptr)) else {
            panic!("an element through a non-pointer: {ptr:?}")
        };
        let TypeDef::Array(_, element) = *self.def(array) else {
            panic!("an element of a pointer to a non-array: {ptr:?}")
        };
        let address = self.ptr_in(element, space);
        let first = self.i32(0);
        self.append(block, address, Op::Gep(array, ptr, vec![first, index]))
    }

    pub fn atomic(&mut self, block: usize, op: Rmw, ptr: V, value: V) -> V {
        let before = self.type_of(value);
        self.append(block, before, Op::AtomicRmw(op, ptr, value))
    }

    pub fn cmpxchg(&mut self, block: usize, ptr: V, expected: V, new: V) -> V {
        let before = self.type_of(new);
        let bit = self.int(1);
        let pair = self.ty(TypeDef::Struct(None, vec![before, bit]));
        let exchanged = self.append(block, pair, Op::CmpXchg(ptr, expected, new));
        self.extract(block, exchanged, 0)
    }

    pub fn phi(&mut self, block: usize, ty: Ty) -> V {
        let made = next_id(&self.insts);
        self.insts.push(Inst { ty, op: Op::Phi(Vec::new()) });
        self.blocks[block].phis.push(made);
        V::Inst(made)
    }

    pub fn set_phi(&mut self, phi: V, incoming: Vec<(V, usize)>) {
        let V::Inst(i) = phi else { panic!("inputs for a phi that is no instruction: {phi:?}") };
        self.insts[i as usize].op = Op::Phi(incoming);
    }

    fn live(&self) -> Vec<bool> {
        let mut live = vec![false; self.insts.len()];
        let mut pending: Vec<InstId> = Vec::new();
        for block in &self.blocks {
            pending.extend_from_slice(&block.body);
            if let Some(Term::CondBr(V::Inst(c), ..)) = block.term {
                pending.push(c);
            }
        }
        while let Some(i) = pending.pop() {
            if std::mem::replace(&mut live[i as usize], true) {
                continue;
            }
            for_each_operand(&self.insts[i as usize].op, |v| {
                if let V::Inst(j) = v
                    && !live[j as usize]
                {
                    pending.push(j);
                }
            });
        }
        live
    }
}

impl Module {
    fn add_md(&mut self, def: MdDef) -> Md {
        let made = Md(next_id(&self.mds));
        self.mds.push(def);
        made
    }

    pub fn md_str(&mut self, s: &str) -> Md {
        self.add_md(MdDef::Str(s.to_owned()))
    }

    pub fn md_value(&mut self, v: V) -> Md {
        let ty = self.type_of(v);
        self.add_md(MdDef::Value(ty, v))
    }

    pub fn md_node(&mut self, ops: Vec<Option<Md>>) -> Md {
        self.add_md(MdDef::Node(ops))
    }

    pub fn named_md(&mut self, name: &str, nodes: Vec<Md>) {
        self.named.push((name.to_owned(), nodes));
    }
}

impl Module {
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

    pub fn term(&self, block: usize) -> Option<Term> {
        self.blocks[block].term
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
}

fn for_each_operand(op: &Op, mut f: impl FnMut(V)) {
    match op {
        Op::Load(v) | Op::Cast(_, v) | Op::Extract(v, _) => f(*v),
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            f(*a);
            f(*b);
        }
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            f(*a);
            f(*b);
            f(*c);
        }
        Op::Call(_, args) => args.iter().copied().for_each(f),
        Op::Gep(_, base, indices) => {
            f(*base);
            indices.iter().copied().for_each(f);
        }
        Op::Phi(incoming) => incoming.iter().for_each(|&(v, _)| f(v)),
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

struct Targets {
    blocks: [BlockId; 2],
    count: usize,
}

impl std::ops::Deref for Targets {
    type Target = [BlockId];

    fn deref(&self) -> &[BlockId] {
        &self.blocks[..self.count]
    }
}

fn successors(term: Option<Term>) -> Targets {
    match term {
        Some(Term::Br(to)) => Targets { blocks: [to, to], count: 1 },
        Some(Term::CondBr(_, on_true, on_false)) => Targets { blocks: [on_true, on_false], count: 2 },
        Some(Term::Ret) | None => Targets { blocks: [0, 0], count: 0 },
    }
}

#[cfg(test)]
pub(super) mod contract_tests;
