// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use super::opt::{Effect, effect};
use super::{Attr, Bin, Cast, Const, Md, MdDef, Module, Op, Rmw, Term, Ty, TypeDef, V, pred};

pub(crate) const STEPS: u64 = 1_000_000;

pub(crate) const EVENTS: usize = 1 << 16;

const QNAN32: u32 = 0x7FC0_0000;
const QNAN64: u64 = 0x7FF8_0000_0000_0000;

const SKIP_PROCEDURAL: u64 = 0x200;

const PTR: u64 = 1 << 62;

const DRAW_CALL: u64 = 1;
const DRAW_EFFECT: u64 = 2;
const DRAW_CELL: u64 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Val {
    S(u64),
    A(Vec<Val>),
}

impl Val {
    pub(crate) fn bits(&self) -> Option<u64> {
        match self {
            Val::S(x) => Some(*x),
            Val::A(_) => None,
        }
    }
}

impl fmt::Display for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Val::S(x) => write!(f, "{x:#x}"),
            Val::A(xs) => {
                f.write_str("{")?;
                for (k, x) in xs.iter().enumerate() {
                    if k > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{x}")?;
                }
                f.write_str("}")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Call { name: String, args: Vec<Val> },
    Shared { global: String, index: u64, value: u64 },
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Call { name, args } => {
                write!(f, "{name}(")?;
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{a}")?;
                }
                f.write_str(")")
            }
            Event::Shared { global, index, value } => write!(f, "{global}[{index}] = {value:#x}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Ret,
    Running,
    Fault(String),
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            End::Ret => f.write_str("ret"),
            End::Running => f.write_str("still running"),
            End::Fault(why) => write!(f, "stopped: {why}"),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Trace {
    pub(crate) events: Vec<Event>,
    pub(crate) end: End,
}

pub(crate) fn run(m: &Module, seed: u64) -> Trace {
    let mut r = Run::new(m, seed);
    let end = match r.go() {
        Ok(()) => End::Ret,
        Err(Stop::Running) => End::Running,
        Err(Stop::Fault(why)) => End::Fault(why),
    };
    Trace { events: r.events, end }
}

pub(crate) type OutputCell = [u64; 5];

pub(crate) fn run_outputs(m: &Module, seed: u64) -> (Trace, BTreeMap<OutputCell, u64>) {
    let mut r = Run::new(m, seed);
    r.outputs = Some(BTreeMap::new());
    let end = match r.go() {
        Ok(()) => End::Ret,
        Err(Stop::Running) => End::Running,
        Err(Stop::Fault(why)) => End::Fault(why),
    };
    (Trace { events: r.events, end }, r.outputs.unwrap_or_default())
}

pub(crate) fn first_difference(a: &Trace, b: &Trace) -> Option<String> {
    let n = a.events.len().min(b.events.len());
    if let Some(k) = (0..n).find(|&k| a.events[k] != b.events[k]) {
        return Some(format!("rank {k}: A {}, B {}", a.events[k], b.events[k]));
    }
    let cut = |t: &Trace| t.end == End::Running && t.events.len() == n;
    if cut(a) || cut(b) || (a.events.len() == b.events.len() && a.end == b.end) {
        return None;
    }
    let next = |t: &Trace| t.events.get(n).map_or_else(|| t.end.to_string(), Event::to_string);
    Some(format!("rank {n}: A {}, B {}", next(a), next(b)))
}

enum Stop {
    Running,
    Fault(String),
}

type R<T> = Result<T, Stop>;

fn fault<T>(why: impl Into<String>) -> R<T> {
    Err(Stop::Fault(why.into()))
}

fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn text(s: &str) -> u64 {
    s.bytes().fold(mix(s.len() as u64), |h, b| mix(h ^ u64::from(b)))
}

#[derive(Clone, Copy)]
struct Mix(u64);

impl Mix {
    fn new(seed: u64, what: u64) -> Mix {
        Mix(mix(mix(seed) ^ what))
    }
    fn word(self, x: u64) -> Mix {
        Mix(mix(self.0.rotate_left(23) ^ x))
    }
    fn val(self, v: &Val) -> Mix {
        match v {
            Val::S(x) => self.word(*x),
            Val::A(xs) => xs.iter().fold(self.word((1 << 63) | xs.len() as u64), |h, x| h.val(x)),
        }
    }
    fn vals(self, vs: &[Val]) -> Mix {
        vs.iter().fold(self.word(vs.len() as u64), |h, v| h.val(v))
    }
}

const INTS: [u32; 16] = [
    0, 1, 2, 3, u32::MAX, 0x8000_0000, 0x7FFF_FFFF, 0xFFFF_FFFE, 0x8000_0001, 0x00FF_FFFF, 0x0100_0000, 0x0080_0000,
    0xFF80_0000, 0xFFFF, 0x1_0000, 0x7FFF_FFC0,
];

const FLOATS: [u32; 24] = [
    0, 0x8000_0000, 0x3F80_0000, 0xBF80_0000, 0x3F00_0000, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000, 0xFFC0_0000,
    0x7F80_0001, 0xFFA0_0000, 0x0000_0001, 0x007F_FFFF, 0x8000_0001, 0x0080_0000, 0x7F7F_FFFF, 0x4B80_0000,
    0x4B7F_FFFF, 0x4F00_0000, 0x4F80_0000, 0xCF00_0000, 0x4476_0000, 0x44F6_0000, 0x3EAA_AAAB,
];

const DOUBLES: [u64; 12] = [
    0,
    1 << 63,
    0x3FF0_0000_0000_0000,
    0xBFF0_0000_0000_0000,
    0x3FE0_0000_0000_0000,
    0x7FF0_0000_0000_0000,
    0xFFF0_0000_0000_0000,
    0x7FF8_0000_0000_0000,
    0x7FF0_0000_0000_0001,
    1,
    0x0010_0000_0000_0000,
    0x7FEF_FFFF_FFFF_FFFF,
];

const HALVES: [u16; 13] =
    [0, 0x8000, 0x3C00, 0xBC00, 0x3800, 0x7C00, 0xFC00, 0x7E00, 0x7C01, 0x0001, 0x03FF, 0x0400, 0x7BFF];

fn word(h: u64) -> u32 {
    let (r, any) = ((h >> 8) as u32, (h >> 32) as u32);
    let sign = any & 0x8000_0000;
    match h & 31 {
        0..=5 => INTS[(r % 16) as usize],
        6 => 1 << (r % 32),
        7 => (1u32 << (r % 32)).wrapping_sub(1 + ((r >> 5) & 1)),
        8 => r % 64,
        9 => (r % 64).wrapping_neg(),
        10..=12 => FLOATS[(r % 24) as usize],
        13 => (((r >> 8) % 4096) as f32).to_bits() | sign,
        14 => (((r >> 8) % 4096) as f32 + 0.5).to_bits() | sign,
        15 => any & 0x807F_FFFF,
        16 => sign | ((r % 254 + 1) << 23) | [0, 1, 0x7F_FFFF, 0x40_0000][(any & 3) as usize],
        _ => any,
    }
}

fn dword(h: u64) -> u64 {
    let g = mix(h ^ 0x6A09_E667_F3BC_C908);
    let lo = word(h);
    match g & 3 {
        0 => u64::from(lo),
        1 => lo as i32 as i64 as u64,
        2 => (u64::from(word(g)) << 32) | u64::from(lo),
        _ => mix(g),
    }
}

fn double(h: u64) -> u64 {
    match h & 7 {
        0 | 1 => DOUBLES[((h >> 8) % 12) as usize],
        2 => f64::from(f32::from_bits(word(h >> 3))).to_bits(),
        3 => (((h >> 8) % 4096) as f64).to_bits() | (((h >> 20) & 1) << 63),
        _ => mix(h),
    }
}

fn half(h: u64) -> u64 {
    if h & 3 == 0 {
        u64::from(HALVES[((h >> 8) % 13) as usize])
    } else {
        u64::from(word(h >> 2)) & 0xFFFF
    }
}

fn below(h: u64, n: u64) -> u64 {
    let n = n.max(1);
    match h & 7 {
        0 => 0,
        1 => n - 1,
        2 => 1 % n,
        3 => n / 2,
        _ => (h >> 8) % n,
    }
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 }
}

fn sext(bits: u32, x: u64) -> i64 {
    let sh = 64 - bits.clamp(1, 64);
    ((x << sh) as i64) >> sh
}

fn kind(m: &Module, ty: Ty) -> &TypeDef {
    &m.types[ty.0 as usize]
}

fn int_bits(m: &Module, ty: Ty) -> Option<u32> {
    match kind(m, ty) {
        TypeDef::Int(b) => Some(*b),
        _ => None,
    }
}

fn leaves(m: &Module, ty: Ty) -> u64 {
    match kind(m, ty) {
        TypeDef::Struct(_, fields) => fields.iter().map(|&f| leaves(m, f)).sum(),
        TypeDef::Array(n, e) => u64::from(*n) * leaves(m, *e),
        _ => 1,
    }
}

fn flatten(v: &Val, out: &mut Vec<u64>) {
    match v {
        Val::S(x) => out.push(*x),
        Val::A(xs) => xs.iter().for_each(|x| flatten(x, out)),
    }
}

fn zero(m: &Module, ty: Ty) -> Val {
    match kind(m, ty) {
        TypeDef::Struct(_, fields) => Val::A(fields.iter().map(|&f| zero(m, f)).collect()),
        TypeDef::Array(n, e) => Val::A((0..*n).map(|_| zero(m, *e)).collect()),
        _ => Val::S(0),
    }
}

fn constant(m: &Module, c: u32) -> Val {
    let (ty, k) = &m.consts[c as usize];
    match k {
        Const::Int(x) => Val::S(*x as u64 & mask(int_bits(m, *ty).unwrap_or(64))),
        Const::Float(b) => Val::S(u64::from(*b)),
        Const::Undef => zero(m, *ty),
        Const::Aggregate(ids) => Val::A(ids.iter().map(|&i| constant(m, i)).collect()),
    }
}

fn ptr(g: u32, off: u64) -> u64 {
    PTR | (u64::from(g) << 32) | (off & 0xFFFF_FFFF)
}

fn md_int(m: &Module, md: Option<Md>) -> Option<i64> {
    match md.and_then(|x| m.mds.get(x.0 as usize)) {
        Some(MdDef::Value(_, v)) => m.int_value(*v),
        _ => None,
    }
}

fn md_ops(m: &Module, md: Option<Md>) -> Vec<Option<Md>> {
    match md.and_then(|x| m.mds.get(x.0 as usize)) {
        Some(MdDef::Node(ops)) => ops.clone(),
        _ => Vec::new(),
    }
}

fn property(m: &Module, tag: i64) -> Option<Option<Md>> {
    let (_, entries) = m.named.iter().find(|(n, _)| n == "dx.entryPoints")?;
    let entry = md_ops(m, entries.first().copied());
    let props = md_ops(m, entry.get(4).copied().flatten());
    props.chunks(2).find(|p| p.len() == 2 && md_int(m, p[0]) == Some(tag)).map(|p| p[1])
}

fn group(m: &Module) -> Option<[u32; 3]> {
    let t = match property(m, 4) {
        Some(t) => md_ops(m, t),
        None => md_ops(m, md_ops(m, property(m, 9)?).first().copied().flatten()),
    };
    let n = |i: usize| md_int(m, t.get(i).copied().flatten()).map(|x| x as u32);
    Some([n(0)?, n(1)?, n(2)?])
}

fn wave(m: &Module) -> Option<u32> {
    let w = md_ops(m, property(m, 11)?);
    md_int(m, w.first().copied().flatten()).map(|x| x as u32)
}

fn atomic(op: Rmw, bits: u32, a: u64, b: u64) -> u64 {
    let (sa, sb) = (sext(bits, a), sext(bits, b));
    (match op {
        Rmw::Xchg => b,
        Rmw::Add => a.wrapping_add(b),
        Rmw::Sub => a.wrapping_sub(b),
        Rmw::And => a & b,
        Rmw::Or => a | b,
        Rmw::Xor => a ^ b,
        Rmw::Max => sa.max(sb) as u64,
        Rmw::Min => sa.min(sb) as u64,
        Rmw::UMax => a.max(b),
        Rmw::UMin => a.min(b),
    }) & mask(bits)
}

fn int_bin(op: Bin, bits: u32, x: u64, y: u64) -> u64 {
    let (w, all) = (u64::from(bits), mask(bits));
    (match op {
        Bin::Add => x.wrapping_add(y),
        Bin::Sub => x.wrapping_sub(y),
        Bin::Mul => x.wrapping_mul(y),
        Bin::UDiv => x.checked_div(y).unwrap_or(all),
        Bin::SDiv => match sext(bits, y) {
            0 => all,
            d => sext(bits, x).wrapping_div(d) as u64,
        },
        Bin::URem => x.checked_rem(y).unwrap_or(all),
        Bin::Shl if y < w => x << y,
        Bin::LShr if y < w => x >> y,
        Bin::Shl | Bin::LShr => 0,
        Bin::AShr => (sext(bits, x) >> y.min(w - 1)) as u64,
        Bin::And => x & y,
        Bin::Or => x | y,
        Bin::Xor => x ^ y,
    }) & all
}

fn fcmp(p: u8, a: f64, b: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        p & 8 != 0
    } else {
        (p & 1 != 0 && a == b) || (p & 2 != 0 && a > b) || (p & 4 != 0 && a < b)
    }
}

fn canon64(r: f64) -> u64 {
    if r.is_nan() { QNAN64 } else { r.to_bits() }
}

fn to_int(v: f64, bits: u32, signed: bool) -> u64 {
    if v.is_nan() {
        return 0;
    }
    let v = v.trunc();
    if signed {
        let top = 2f64.powi(bits as i32 - 1);
        let r = if v < -top {
            -(top as i128)
        } else if v >= top {
            top as i128 - 1
        } else {
            v as i128
        };
        r as u64 & mask(bits)
    } else if v <= 0.0 {
        0
    } else if v >= 2f64.powi(bits as i32) {
        mask(bits)
    } else {
        v as u64
    }
}

fn pick(p: u64, q: u64, a: f64, b: f64, max: bool) -> Option<u64> {
    Some(match (a.is_nan(), b.is_nan()) {
        (true, true) => return None,
        (true, false) => q,
        (false, true) => p,
        _ if a == b => {
            if a.is_sign_negative() != max {
                p
            } else {
                q
            }
        }
        _ if (a > b) == max => p,
        _ => q,
    })
}

fn bfe(bits: u32, width: u64, offset: u64, v: u64, signed: bool) -> u64 {
    let (w, all) = (u64::from(bits), mask(bits));
    let (width, offset) = (width & (w - 1), offset & (w - 1));
    if width == 0 {
        0
    } else if width + offset < w {
        let up = (v << (w - width - offset)) & all;
        if signed { (sext(bits, up) >> (w - width)) as u64 & all } else { up >> (w - width) }
    } else if signed {
        (sext(bits, v) >> offset) as u64 & all
    } else {
        v >> offset
    }
}

fn bfi(bits: u32, width: u64, offset: u64, v: u64, base: u64) -> u64 {
    let (w, all) = (u64::from(bits), mask(bits));
    let (width, offset) = (width & (w - 1), offset & (w - 1));
    let field = (((1u64 << width) - 1) << offset) & all;
    ((v << offset) & field) | (base & !field & all)
}

struct Run<'a> {
    m: &'a Module,
    seed: u64,
    ftz: bool,
    group: Option<[u32; 3]>,
    wave: Option<u32>,
    live: Vec<bool>,
    consts: Vec<Val>,
    vals: Vec<Option<Val>>,
    inits: Vec<Option<Vec<u64>>>,
    names: Vec<u64>,
    places: Vec<u64>,
    cells: HashMap<(u32, u64), u64>,
    events: Vec<Event>,
    steps: u64,
    outputs: Option<BTreeMap<OutputCell, u64>>,
}

impl<'a> Run<'a> {
    fn new(m: &'a Module, seed: u64) -> Self {
        let consts: Vec<Val> = (0..m.consts.len() as u32).map(|c| constant(m, c)).collect();
        let inits = m
            .globals
            .iter()
            .map(|g| {
                g.init.map(|c| {
                    let mut out = Vec::new();
                    flatten(&consts[c as usize], &mut out);
                    out
                })
            })
            .collect();
        Run {
            m,
            seed,
            ftz: m.funcs.iter().any(|f| f.body && f.attr == Some(Attr::Ftz)),
            group: group(m),
            wave: wave(m),
            live: m.live(),
            consts,
            vals: vec![None; m.insts.len()],
            inits,
            names: m.funcs.iter().map(|f| text(&f.name)).collect(),
            places: m.globals.iter().map(|g| text(&g.name)).collect(),
            cells: HashMap::new(),
            events: Vec::new(),
            steps: 0,
            outputs: None,
        }
    }

    fn go(&mut self) -> R<()> {
        let m = self.m;
        let (mut b, mut from) = (0usize, usize::MAX);
        loop {
            let Some(blk) = m.blocks.get(b) else {
                return fault(format!("no block {b}"));
            };
            let mut joined = Vec::with_capacity(blk.phis.len());
            for &p in &blk.phis {
                if !self.live[p as usize] {
                    continue;
                }
                let Op::Phi(incoming) = &m.insts[p as usize].op else {
                    return fault(format!("%{p}, a join, is no phi"));
                };
                let Some(&(v, _)) = incoming.iter().find(|x| x.1 == from) else {
                    return fault(format!("%{p} has no value from block {from}"));
                };
                joined.push((p, self.get(v)?));
            }
            for (p, x) in joined {
                self.vals[p as usize] = Some(x);
            }
            for &i in &blk.body {
                self.step()?;
                if let Some(x) = self.exec(i)? {
                    self.vals[i as usize] = Some(x);
                }
            }
            self.step()?;
            let next = match blk.term {
                Some(Term::Ret) => return Ok(()),
                Some(Term::Br(t)) => t,
                Some(Term::CondBr(c, t, f)) => {
                    if self.scalar(c)? & 1 != 0 {
                        t
                    } else {
                        f
                    }
                }
                None => return fault(format!("block {b} has no end")),
            };
            (from, b) = (b, next);
        }
    }

    fn step(&mut self) -> R<()> {
        self.steps += 1;
        if self.steps > STEPS { Err(Stop::Running) } else { Ok(()) }
    }

    fn push(&mut self, e: Event) -> R<()> {
        if self.events.len() >= EVENTS {
            return Err(Stop::Running);
        }
        self.events.push(e);
        Ok(())
    }

    fn get(&self, v: V) -> R<Val> {
        match v {
            V::Inst(i) => match self.vals.get(i as usize) {
                Some(Some(x)) => Ok(x.clone()),
                _ => fault(format!("%{i} read before it is made")),
            },
            V::Const(c) => Ok(self.consts[c as usize].clone()),
            V::Global(g) => Ok(Val::S(ptr(g, 0))),
            V::Func(_) => fault("a function as a value"),
        }
    }

    fn scalar(&self, v: V) -> R<u64> {
        match self.get(v)? {
            Val::S(x) => Ok(x),
            Val::A(_) => fault("an aggregate where a scalar is read"),
        }
    }

    fn flush(&self, x: u32) -> u32 {
        if self.ftz && x & 0x7F80_0000 == 0 { x & 0x8000_0000 } else { x }
    }

    fn f32_in(&self, x: u64) -> f32 {
        f32::from_bits(self.flush(x as u32))
    }

    fn f32_out(&self, r: f32) -> u64 {
        u64::from(if r.is_nan() { QNAN32 } else { self.flush(r.to_bits()) })
    }

    fn float(&self, ty: Ty, x: u64) -> R<f64> {
        match kind(self.m, ty) {
            TypeDef::Float => Ok(f64::from(self.f32_in(x))),
            TypeDef::Double => Ok(f64::from_bits(x)),
            t => fault(format!("a float of type {t:?}")),
        }
    }

    fn exec(&mut self, i: u32) -> R<Option<Val>> {
        let m = self.m;
        let inst = &m.insts[i as usize];
        let ty = inst.ty;
        let s = |x: u64| Ok(Some(Val::S(x)));
        match &inst.op {
            Op::Bin(op, a, b) => {
                let (x, y) = (self.scalar(*a)?, self.scalar(*b)?);
                s(self.bin(ty, *op, x, y)?)
            }
            Op::Cmp(p, a, b) => {
                let (x, y) = (self.scalar(*a)?, self.scalar(*b)?);
                s(u64::from(self.cmp(m.type_of(*a), *p, x, y)?))
            }
            Op::Select(c, a, b) => {
                let c = self.scalar(*c)? & 1 != 0;
                Ok(Some(self.get(if c { *a } else { *b })?))
            }
            Op::Cast(op, a) => {
                let x = self.scalar(*a)?;
                s(self.cast(*op, m.type_of(*a), ty, x)?)
            }
            Op::Extract(a, n) => match self.get(*a)? {
                Val::A(mut xs) if (*n as usize) < xs.len() => Ok(Some(xs.swap_remove(*n as usize))),
                _ => fault(format!("%{i} extracts field {n} of what has none")),
            },
            Op::Call(f, args) => self.call(*f, args, ty),
            Op::Phi(_) => fault(format!("%{i}, a phi, among a block's instructions")),
            Op::Gep(src, p, idx) => {
                let (g, mut off) = self.at(self.scalar(*p)?)?;
                let mut at = *src;
                for (k, &ix) in idx.iter().enumerate() {
                    let n = sext(int_bits(m, m.type_of(ix)).unwrap_or(64), self.scalar(ix)?) as u64;
                    if k == 0 {
                        off = off.wrapping_add(n.wrapping_mul(leaves(m, at)));
                        continue;
                    }
                    match kind(m, at) {
                        TypeDef::Array(_, e) => {
                            off = off.wrapping_add(n.wrapping_mul(leaves(m, *e)));
                            at = *e;
                        }
                        TypeDef::Struct(_, fields) if (n as usize) < fields.len() => {
                            off = off.wrapping_add(fields[..n as usize].iter().map(|&f| leaves(m, f)).sum::<u64>());
                            at = fields[n as usize];
                        }
                        t => return fault(format!("%{i} indexes {t:?}")),
                    }
                }
                s(ptr(g, off))
            }
            Op::Load(p) => {
                let (g, off) = self.at(self.scalar(*p)?)?;
                Ok(Some(self.read(g, off, ty)))
            }
            Op::Store(p, v) => {
                let (g, off) = self.at(self.scalar(*p)?)?;
                let mut xs = Vec::new();
                flatten(&self.get(*v)?, &mut xs);
                for (k, x) in xs.into_iter().enumerate() {
                    self.write(g, off + k as u64, x)?;
                }
                Ok(None)
            }
            Op::AtomicRmw(op, p, v) => {
                let at = m.type_of(*v);
                let bits = int_bits(m, at).unwrap_or(32);
                let (g, off) = self.at(self.scalar(*p)?)?;
                let x = self.scalar(*v)?;
                let old = self.cell(g, off, at) & mask(bits);
                self.write(g, off, atomic(*op, bits, old, x))?;
                s(old)
            }
            Op::CmpXchg(p, c, n) => {
                let at = m.type_of(*n);
                let bits = int_bits(m, at).unwrap_or(32);
                let (g, off) = self.at(self.scalar(*p)?)?;
                let (c, n) = (self.scalar(*c)?, self.scalar(*n)?);
                let old = self.cell(g, off, at) & mask(bits);
                let swapped = old == c & mask(bits);
                if swapped {
                    self.write(g, off, n)?;
                }
                Ok(Some(Val::A(vec![Val::S(old), Val::S(u64::from(swapped))])))
            }
        }
    }

    fn bin(&self, ty: Ty, op: Bin, x: u64, y: u64) -> R<u64> {
        match kind(self.m, ty) {
            &TypeDef::Int(bits) => Ok(int_bin(op, bits, x, y)),
            TypeDef::Float => {
                let (a, b) = (self.f32_in(x), self.f32_in(y));
                let r = match op {
                    Bin::Add => a + b,
                    Bin::Sub => a - b,
                    Bin::Mul => a * b,
                    Bin::UDiv | Bin::SDiv => a / b,
                    Bin::URem => a % b,
                    _ => return fault(format!("f32 {op:?}")),
                };
                Ok(self.f32_out(r))
            }
            TypeDef::Double => {
                let (a, b) = (f64::from_bits(x), f64::from_bits(y));
                let r = match op {
                    Bin::Add => a + b,
                    Bin::Sub => a - b,
                    Bin::Mul => a * b,
                    Bin::UDiv | Bin::SDiv => a / b,
                    Bin::URem => a % b,
                    _ => return fault(format!("f64 {op:?}")),
                };
                Ok(canon64(r))
            }
            t => fault(format!("{op:?} on {t:?}")),
        }
    }

    fn cmp(&self, ty: Ty, p: u8, x: u64, y: u64) -> R<bool> {
        match kind(self.m, ty) {
            &TypeDef::Int(bits) => {
                let (sx, sy) = (sext(bits, x), sext(bits, y));
                Ok(match p {
                    pred::EQ => x == y,
                    pred::NE => x != y,
                    pred::IUGT => x > y,
                    pred::IUGE => x >= y,
                    pred::IULT => x < y,
                    pred::IULE => x <= y,
                    pred::SGT => sx > sy,
                    pred::SGE => sx >= sy,
                    pred::SLT => sx < sy,
                    pred::SLE => sx <= sy,
                    _ => return fault(format!("integer compare {p}")),
                })
            }
            TypeDef::Ptr(..) if matches!(p, pred::EQ | pred::NE) => Ok((x == y) == (p == pred::EQ)),
            TypeDef::Float | TypeDef::Double if p < 16 => Ok(fcmp(p, self.float(ty, x)?, self.float(ty, y)?)),
            t => fault(format!("compare {p} of {t:?}")),
        }
    }

    fn cast(&self, op: Cast, from: Ty, to: Ty, x: u64) -> R<u64> {
        let m = self.m;
        let floats = |t: Ty| matches!(kind(m, t), TypeDef::Float | TypeDef::Double);
        Ok(match (op, int_bits(m, from), int_bits(m, to)) {
            (Cast::Bitcast, ..) => x,
            (Cast::ZExt, Some(_), Some(t)) => x & mask(t),
            (Cast::SExt, Some(f), Some(t)) => sext(f, x) as u64 & mask(t),
            (Cast::Trunc, Some(_), Some(t)) => x & mask(t),
            (Cast::FpToSi | Cast::FpToUi, None, Some(t)) if floats(from) => {
                to_int(self.float(from, x)?, t, op == Cast::FpToSi)
            }
            (Cast::UiToFp, Some(f), None) => match kind(m, to) {
                TypeDef::Float => u64::from(((x & mask(f)) as f32).to_bits()),
                TypeDef::Double => ((x & mask(f)) as f64).to_bits(),
                t => return fault(format!("uitofp to {t:?}")),
            },
            (Cast::SiToFp, Some(f), None) => match kind(m, to) {
                TypeDef::Float => u64::from((sext(f, x) as f32).to_bits()),
                TypeDef::Double => (sext(f, x) as f64).to_bits(),
                t => return fault(format!("sitofp to {t:?}")),
            },
            _ => return fault(format!("{op:?} from {:?} to {:?}", kind(m, from), kind(m, to))),
        })
    }

    fn at(&self, p: u64) -> R<(u32, u64)> {
        let g = ((p >> 32) & 0x3FFF_FFFF) as u32;
        if p & PTR == 0 || g as usize >= self.m.globals.len() {
            return fault(format!("{p:#x} points to no global"));
        }
        Ok((g, p & 0xFFFF_FFFF))
    }

    fn cell(&self, g: u32, off: u64, ty: Ty) -> u64 {
        let off = off & 0xFFFF_FFFF;
        if let Some(&x) = self.cells.get(&(g, off)) {
            return x;
        }
        if let Some(&x) = self.inits[g as usize].as_ref().and_then(|init| init.get(off as usize)) {
            return x;
        }
        let h = Mix::new(self.seed, DRAW_CELL).word(self.places[g as usize]).word(off).0;
        self.input(h, ty).bits().unwrap_or(h)
    }

    fn read(&self, g: u32, off: u64, ty: Ty) -> Val {
        let m = self.m;
        let fields: Vec<Ty> = match kind(m, ty) {
            TypeDef::Struct(_, fields) => fields.clone(),
            TypeDef::Array(n, e) => vec![*e; *n as usize],
            _ => return Val::S(self.cell(g, off, ty)),
        };
        let mut at = off;
        Val::A(
            fields
                .into_iter()
                .map(|f| {
                    let v = self.read(g, at, f);
                    at += leaves(m, f);
                    v
                })
                .collect(),
        )
    }

    fn write(&mut self, g: u32, off: u64, x: u64) -> R<()> {
        let off = off & 0xFFFF_FFFF;
        self.cells.insert((g, off), x);
        let global = &self.m.globals[g as usize];
        if global.space == 3 {
            self.push(Event::Shared {
                global: global.name.clone(),
                index: off,
                value: x,
            })?;
        }
        Ok(())
    }

    fn input(&self, h: u64, ty: Ty) -> Val {
        let m = self.m;
        match kind(m, ty) {
            TypeDef::Int(1) => Val::S(mix(h) & 1),
            TypeDef::Int(16) => Val::S(half(h)),
            &TypeDef::Int(b) if b <= 32 => Val::S(u64::from(word(h)) & mask(b)),
            &TypeDef::Int(b) => Val::S(dword(h) & mask(b)),
            TypeDef::Float => Val::S(u64::from(word(h))),
            TypeDef::Double => Val::S(double(h)),
            TypeDef::Struct(_, fields) => Val::A(
                fields
                    .iter()
                    .enumerate()
                    .map(|(k, &f)| self.input(mix(h ^ (k as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407)), f))
                    .collect(),
            ),
            TypeDef::Array(n, e) => Val::A(
                (0..u64::from(*n))
                    .map(|k| self.input(mix(h ^ (k + 1).wrapping_mul(0xA24B_AED4_963E_E407)), *e))
                    .collect(),
            ),
            _ => Val::S(h),
        }
    }

    fn ranged(&self, code: i64, a: &[Val], h: u64) -> Option<Val> {
        let c = a.get(1).and_then(Val::bits).unwrap_or(0).min(2) as usize;
        let g = self.group.unwrap_or([1024, 1024, 64]).map(u64::from);
        let n = match code {
            93 => 65_535 * g[c],
            94 => 65_535,
            95 => g[c],
            96 => g.iter().product::<u64>().min(1024),
            111 => u64::from(self.wave.unwrap_or(128)),
            112 => return Some(Val::S(u64::from(self.wave.unwrap_or(4 << ((h >> 8) % 6))))),
            _ => return None,
        };
        Some(Val::S(below(h, n)))
    }

    fn call(&mut self, f: u32, args: &[V], ty: Ty) -> R<Option<Val>> {
        let m = self.m;
        let Some(func) = m.funcs.get(f as usize) else {
            return fault(format!("a call of function {f}, which is not declared"));
        };
        let mut a = Vec::with_capacity(args.len());
        for &v in args {
            a.push(self.get(v)?);
        }
        let void = m.is_void(ty);
        let code = if func.name.starts_with("dx.op.") { args.first().and_then(|&v| m.int_value(v)) } else { None };
        if let Some(code) = code {
            if let (Some(cells), 171 | 172) = (&mut self.outputs, code) {
                let bits = |k: usize| a.get(k).and_then(Val::bits);
                let (Some(id), Some(row), Some(col), Some(value), Some(at)) = (bits(1), bits(2), bits(3), bits(4), bits(5))
                else {
                    return fault("a mesh output store without its five operands");
                };
                cells.insert([code as u64, id, row, col, at], value);
                return Ok(None);
            }
            if let Some(r) = self.dx_op(code, ty, args, &a) {
                return Ok(Some(r));
            }
            let h = Mix::new(self.seed, DRAW_CALL).word(self.names[f as usize]).vals(&a).0;
            if let Some(r) = self.ranged(code, &a, h) {
                return Ok(Some(r));
            }
        }
        let flags = match code {
            Some(178) => Some(1),
            Some(179) => Some(3),
            _ => None,
        };
        if let Some(k) = flags
            && let Some(Val::S(x)) = a.get_mut(k)
        {
            *x &= !SKIP_PROCEDURAL;
        }
        match effect(func) {
            Effect::Pure | Effect::Reads => {
                let key = match code {
                    Some(57 | 217 | 218) if a.len() > 1 => &a[..a.len() - 1],
                    _ => &a[..],
                };
                let h = Mix::new(self.seed, DRAW_CALL).word(self.names[f as usize]).vals(key).0;
                Ok((!void).then(|| self.input(h, ty)))
            }
            Effect::Lanes | Effect::Writes => {
                let rank = self.events.len() as u64;
                let h = Mix::new(self.seed, DRAW_EFFECT).word(self.names[f as usize]).vals(&a).word(rank).0;
                self.push(Event::Call {
                    name: func.name.clone(),
                    args: a,
                })?;
                Ok((!void).then(|| self.input(h, ty)))
            }
        }
    }

    fn dx_op(&self, code: i64, ty: Ty, args: &[V], a: &[Val]) -> Option<Val> {
        let m = self.m;
        let x = |k: usize| a.get(k).and_then(Val::bits);
        let arg = |k: usize| args.get(k).map(|&v| m.type_of(v));
        let arg_bits = |k: usize| arg(k).and_then(|t| int_bits(m, t));
        let ret_bits = int_bits(m, ty);
        let s = |v: u64| Some(Val::S(v));
        match code {
            6 => match kind(m, ty) {
                TypeDef::Float => s(u64::from(self.flush(x(1)? as u32) & 0x7FFF_FFFF)),
                TypeDef::Double => s(x(1)? & !(1 << 63)),
                _ => None,
            },
            8..=11 => {
                let (nan, inf, normal) = match kind(m, arg(1)?) {
                    TypeDef::Float => {
                        let v = f32::from_bits(x(1)? as u32);
                        (v.is_nan(), v.is_infinite(), v.is_normal())
                    }
                    TypeDef::Double => {
                        let v = f64::from_bits(x(1)?);
                        (v.is_nan(), v.is_infinite(), v.is_normal())
                    }
                    _ => return None,
                };
                s(u64::from(match code {
                    8 => nan,
                    9 => inf,
                    10 => !nan && !inf,
                    _ => normal,
                }))
            }
            26..=29 => match kind(m, ty) {
                TypeDef::Float => {
                    let v = self.f32_in(x(1)?);
                    s(self.f32_out(match code {
                        26 => v.round_ties_even(),
                        27 => v.floor(),
                        28 => v.ceil(),
                        _ => v.trunc(),
                    }))
                }
                TypeDef::Double => {
                    let v = f64::from_bits(x(1)?);
                    s(canon64(match code {
                        26 => v.round_ties_even(),
                        27 => v.floor(),
                        28 => v.ceil(),
                        _ => v.trunc(),
                    }))
                }
                _ => None,
            },
            30 => {
                let b = ret_bits?;
                s((x(1)? & mask(b)).reverse_bits() >> (64 - b))
            }
            31..=34 => {
                let w = arg_bits(1)?;
                let v = x(1)? & mask(w);
                let none = mask(ret_bits?);
                let top = |v: u64| if v == 0 { none } else { u64::from(v.leading_zeros() - (64 - w)) };
                s(match code {
                    31 => u64::from(v.count_ones()),
                    32 if v == 0 => none,
                    32 => u64::from(v.trailing_zeros()),
                    33 => top(v),
                    _ => top(if (v >> (w - 1)) & 1 != 0 { !v & mask(w) } else { v }),
                })
            }
            35 | 36 => {
                let max = code == 35;
                match kind(m, ty) {
                    TypeDef::Float => {
                        let (p, q) = (self.flush(x(1)? as u32), self.flush(x(2)? as u32));
                        let (a, b) = (f64::from(f32::from_bits(p)), f64::from(f32::from_bits(q)));
                        s(pick(u64::from(p), u64::from(q), a, b, max).unwrap_or(u64::from(QNAN32)))
                    }
                    TypeDef::Double => {
                        let (p, q) = (x(1)?, x(2)?);
                        s(pick(p, q, f64::from_bits(p), f64::from_bits(q), max).unwrap_or(QNAN64))
                    }
                    _ => None,
                }
            }
            37..=40 => {
                let b = ret_bits?;
                let (p, q) = (x(1)?, x(2)?);
                let (sp, sq) = (sext(b, p), sext(b, q));
                s(match code {
                    37 => if sp >= sq { p } else { q },
                    38 => if sp <= sq { p } else { q },
                    39 => p.max(q),
                    _ => p.min(q),
                })
            }
            41 | 42 => {
                let w = arg_bits(1)?;
                let (p, q) = (x(1)?, x(2)?);
                let full = if code == 41 {
                    (i128::from(sext(w, p)) * i128::from(sext(w, q))) as u128
                } else {
                    u128::from(p) * u128::from(q)
                };
                let all = u128::from(mask(w));
                Some(Val::A(vec![Val::S(((full >> w) & all) as u64), Val::S((full & all) as u64)]))
            }
            43 => {
                let all = mask(arg_bits(1)?);
                let (p, q) = (x(1)?, x(2)?);
                let (d, r) = p.checked_div(q).zip(p.checked_rem(q)).unwrap_or((all, all));
                Some(Val::A(vec![Val::S(d), Val::S(r)]))
            }
            48 | 49 => s(x(1)?.wrapping_mul(x(2)?).wrapping_add(x(3)?) & mask(ret_bits?)),
            51 | 52 => s(bfe(ret_bits?, x(1)?, x(2)?, x(3)?, code == 51)),
            53 => s(bfi(ret_bits?, x(1)?, x(2)?, x(3)?, x(4)?)),
            _ => None,
        }
    }
}
