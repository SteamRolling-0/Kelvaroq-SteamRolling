// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use crate::ShaderError;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{EXEC, Exit, Inst, Program, Reg, VCC, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bool(u32);

impl Bool {
    pub const FALSE: Bool = Bool(0);
    pub const TRUE: Bool = Bool(1);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Atom {
    Lane(Value),
    Uniform(Value),
    Phi(Value),
    Quad(Value),
    QuadLive(Value),
    Opaque(Value, Value),
    Constant(u64),
}

impl Atom {
    pub fn values(self) -> impl Iterator<Item = Value> {
        let (a, b) = match self {
            Atom::Lane(v) | Atom::Uniform(v) | Atom::Phi(v) | Atom::Quad(v) | Atom::QuadLive(v) => (Some(v), None),
            Atom::Opaque(lo, hi) => (Some(lo), (hi != lo).then_some(hi)),
            Atom::Constant(_) => (None, None),
        };
        a.into_iter().chain(b)
    }
}

#[derive(Debug, Clone)]
pub struct Bools {
    nodes: Vec<(u32, Bool, Bool)>,
    unique: Map<(u32, Bool, Bool), Bool>,
    memo: Map<(Bool, Bool, Bool), Bool>,
    atoms: Vec<Atom>,
    born: Vec<usize>,
    ids: Map<Atom, u32>,
    overflow: bool,
}

type Map<K, V> = HashMap<K, V, BuildHasherDefault<WordHash>>;
type Set<K> = HashSet<K, BuildHasherDefault<WordHash>>;

#[derive(Debug, Default, Clone, Copy)]
struct WordHash(u64);

impl WordHash {
    const MULTIPLIER: u64 = 0x517c_c1b7_2722_0a95;

    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(Self::MULTIPLIER);
    }
}

impl Hasher for WordHash {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.add(u64::from(byte));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
}

const TERMINAL: u32 = u32::MAX;
const NODE_BUDGET: usize = 1 << 21;
const MAX_MEET: usize = 1 << 16;
const MAX_ROUNDS: usize = 256;
const TOO_LARGE: ShaderError = ShaderError::Isa { offset: 0, reason: "lane conditions too large" };

struct VarSet(Vec<u64>);

impl VarSet {
    fn new(vars: usize) -> Self {
        VarSet(vec![0; vars.div_ceil(64)])
    }

    fn add(&mut self, v: u32) -> bool {
        let (word, bit) = (v as usize / 64, 1u64 << (v % 64));
        let fresh = self.0[word] & bit == 0;
        self.0[word] |= bit;
        fresh
    }

    fn ascending(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().zip(0u32..).flat_map(|(&bits, word)| {
            let mut left = bits;
            std::iter::from_fn(move || {
                let low = (left != 0).then(|| left.trailing_zeros())?;
                left &= left - 1;
                Some(word * 64 + low)
            })
        })
    }
}

const MAX_MEETS: usize = 1 << 18;

#[derive(Debug, Default)]
pub struct Meets {
    none: Set<Box<[u32]>>,
}

impl Bools {
    fn new() -> Self {
        Bools {
            nodes: vec![
                (TERMINAL, Bool::FALSE, Bool::FALSE),
                (TERMINAL, Bool::TRUE, Bool::TRUE),
            ],
            unique: Map::default(),
            memo: Map::default(),
            atoms: Vec::new(),
            born: Vec::new(),
            ids: Map::default(),
            overflow: false,
        }
    }

    fn reversed(&self) -> Self {
        let mut b = Bools::new();
        b.atoms = self.atoms.iter().rev().copied().collect();
        b.born = self.born.iter().rev().copied().collect();
        b.ids = b.atoms.iter().enumerate().map(|(v, &a)| (a, v as u32)).collect();
        b
    }

    fn same_nodes(&self) -> Self {
        Bools {
            nodes: self.nodes.clone(),
            unique: self.unique.clone(),
            memo: Map::default(),
            atoms: self.atoms.clone(),
            born: self.born.clone(),
            ids: self.ids.clone(),
            overflow: self.overflow,
        }
    }

    fn import(&mut self, other: &Bools, x: Bool, memo: &mut Map<Bool, Bool>) -> Bool {
        if x == Bool::TRUE || x == Bool::FALSE {
            return x;
        }
        if let Some(&r) = memo.get(&x) {
            return r;
        }
        let (v, lo, hi) = other.nodes[x.0 as usize];
        let lo = self.import(other, lo, memo);
        let hi = self.import(other, hi, memo);
        let var = self.ids[&other.atoms[v as usize]];
        let var = self.mk(var, Bool::FALSE, Bool::TRUE);
        let r = self.ite(var, hi, lo);
        memo.insert(x, r);
        r
    }

    fn branches(&self, b: Bool) -> Option<(u32, Bool, Bool)> {
        (b.0 > Bool::TRUE.0).then(|| self.nodes[b.0 as usize])
    }

    fn walk(&self, b: Bool, done: &mut Set<Bool>, meet: &mut impl FnMut(u32)) {
        let Some((v, lo, hi)) = self.branches(b) else {
            return;
        };
        if done.insert(b) {
            meet(v);
            self.walk(hi, done, meet);
            self.walk(lo, done, meet);
        }
    }

    pub fn node(&self, b: Bool) -> Option<(Atom, Bool, Bool)> {
        self.branches(b).map(|(v, lo, hi)| (self.atoms[v as usize], lo, hi))
    }

    pub fn support(&self, b: Bool) -> Vec<Atom> {
        let mut present = VarSet::new(self.atoms.len());
        self.walk(b, &mut Set::default(), &mut |v| {
            present.add(v);
        });
        present.ascending().map(|v| self.atoms[v as usize]).collect()
    }

    fn vars(&self, b: Bool) -> Vec<u32> {
        let mut present = VarSet::new(self.atoms.len());
        let mut first_met = Vec::new();
        self.walk(b, &mut Set::default(), &mut |v| {
            if present.add(v) {
                first_met.push(v);
            }
        });
        first_met
    }

    fn mk(&mut self, v: u32, lo: Bool, hi: Bool) -> Bool {
        use std::collections::hash_map::Entry;
        if lo == hi {
            return lo;
        }
        let next = Bool(self.nodes.len() as u32);
        match self.unique.entry((v, lo, hi)) {
            Entry::Occupied(known) => *known.get(),
            Entry::Vacant(_) if self.nodes.len() >= NODE_BUDGET => {
                self.overflow = true;
                Bool::FALSE
            }
            Entry::Vacant(slot) => {
                self.nodes.push((v, lo, hi));
                *slot.insert(next)
            }
        }
    }

    fn split(&self, b: Bool, v: u32) -> (Bool, Bool) {
        match self.nodes[b.0 as usize] {
            (top, lo, hi) if top == v => (lo, hi),
            _ => (b, b),
        }
    }

    fn ite(&mut self, f: Bool, g: Bool, h: Bool) -> Bool {
        if f == Bool::TRUE || g == h {
            return g;
        }
        if f == Bool::FALSE {
            return h;
        }
        if g == Bool::TRUE && h == Bool::FALSE {
            return f;
        }
        if let Some(&known) = self.memo.get(&(f, g, h)) {
            return known;
        }
        let top = |b: Bool| self.nodes[b.0 as usize].0;
        let v = top(f).min(top(g)).min(top(h));
        let (f0, f1) = self.split(f, v);
        let (g0, g1) = self.split(g, v);
        let (h0, h1) = self.split(h, v);
        let lo = self.ite(f0, g0, h0);
        let hi = self.ite(f1, g1, h1);
        let r = self.mk(v, lo, hi);
        self.memo.insert((f, g, h), r);
        r
    }

    fn create_var(&mut self, atom: Atom, born: usize) -> Bool {
        let v = match self.ids.get(&atom) {
            Some(&v) => v,
            None => {
                let v = self.atoms.len() as u32;
                self.atoms.push(atom);
                self.born.push(born);
                self.ids.insert(atom, v);
                v
            }
        };
        self.mk(v, Bool::FALSE, Bool::TRUE)
    }

    pub(crate) fn and(&mut self, a: Bool, b: Bool) -> Bool {
        self.ite(a, b, Bool::FALSE)
    }

    pub(crate) fn or(&mut self, a: Bool, b: Bool) -> Bool {
        self.ite(a, Bool::TRUE, b)
    }

    pub(crate) fn not(&mut self, a: Bool) -> Bool {
        self.ite(a, Bool::FALSE, Bool::TRUE)
    }

    pub(crate) fn xor(&mut self, a: Bool, b: Bool) -> Bool {
        let nb = self.not(b);
        self.ite(a, nb, b)
    }

    pub fn meet(&self, all: &[(Bool, bool)]) -> bool {
        self.meet_seen(all, &mut Meets::default())
    }

    pub fn meet_seen(&self, all: &[(Bool, bool)], seen: &mut Meets) -> bool {
        self.meet_within(all, MAX_MEET, seen)
    }

    fn meet_within(&self, all: &[(Bool, bool)], mut budget: usize, seen: &mut Meets) -> bool {
        let mut work = all
            .iter()
            .map(|&(b, holds)| b.0 << 1 | u32::from(holds))
            .collect();
        self.meet_in(0, &mut work, &mut budget, seen)
    }

    fn meet_in(
        &self,
        at: usize,
        work: &mut Vec<u32>,
        budget: &mut usize,
        seen: &mut Meets,
    ) -> bool {
        let mut kept = at;
        for i in at..work.len() {
            let (b, holds) = (work[i] >> 1, work[i] & 1 != 0);
            if b > Bool::TRUE.0 {
                work[kept] = work[i];
                kept += 1;
            } else if (b == Bool::TRUE.0) != holds {
                work.truncate(at);
                return false;
            }
        }
        work.truncate(kept);
        if kept == at || *budget == 0 {
            work.truncate(at);
            return true;
        }
        work[at..].sort_unstable();
        let mut end = at + 1;
        for i in at + 1..kept {
            if work[i] != work[end - 1] {
                work[end] = work[i];
                end += 1;
            }
        }
        work.truncate(end);
        if seen.none.contains(&work[at..]) {
            work.truncate(at);
            return false;
        }
        *budget -= 1;
        let top = |code: u32| self.nodes[(code >> 1) as usize].0;
        let v = work[at..].iter().map(|&c| top(c)).min().expect("not empty");
        let mut found = false;
        for value in [false, true] {
            for i in at..end {
                let (lo, hi) = self.split(Bool(work[i] >> 1), v);
                work.push((if value { hi } else { lo }).0 << 1 | work[i] & 1);
            }
            if self.meet_in(end, work, budget, seen) {
                found = true;
                break;
            }
        }
        if !found && seen.none.len() < MAX_MEETS {
            seen.none.insert(work[at..end].into());
        }
        work.truncate(at);
        found
    }

    pub(crate) fn implies(&mut self, a: Bool, b: Bool) -> bool {
        let not_b = self.not(b);
        self.and(a, not_b) == Bool::FALSE
    }

    fn restrict(&mut self, b: Bool, v: u32, value: bool, memo: &mut Map<Bool, Bool>) -> Bool {
        let (bv, lo, hi) = self.nodes[b.0 as usize];
        if bv == TERMINAL || bv > v {
            return b;
        }
        if bv == v {
            return if value { hi } else { lo };
        }
        if let Some(&r) = memo.get(&b) {
            return r;
        }
        let l = self.restrict(lo, v, value, memo);
        let h = self.restrict(hi, v, value, memo);
        let r = self.mk(bv, l, h);
        memo.insert(b, r);
        r
    }

    pub(crate) fn overflowed(&self) -> bool {
        self.overflow
    }

    pub(crate) fn var(&mut self, atom: Atom) -> Option<Bool> {
        let v = *self.ids.get(&atom)?;
        Some(self.mk(v, Bool::FALSE, Bool::TRUE))
    }

    pub(crate) fn compose(&mut self, b: Bool, var: Bool, f: Bool) -> Bool {
        let v = self.nodes[var.0 as usize].0;
        if v == TERMINAL {
            return b;
        }
        let hi = self.restrict(b, v, true, &mut Map::default());
        let lo = self.restrict(b, v, false, &mut Map::default());
        self.ite(f, hi, lo)
    }

    pub(crate) fn forget_where(&mut self, b: Bool, gone: &dyn Fn(usize) -> bool) -> Bool {
        fn go(s: &mut Bools, b: Bool, gone: &dyn Fn(usize) -> bool, memo: &mut Map<Bool, Bool>) -> Bool {
            let (v, lo, hi) = s.nodes[b.0 as usize];
            if v == TERMINAL {
                return b;
            }
            if let Some(&r) = memo.get(&b) {
                return r;
            }
            let lo = go(s, lo, gone, memo);
            let hi = go(s, hi, gone, memo);
            let r = if gone(s.born[v as usize]) { s.or(lo, hi) } else { s.mk(v, lo, hi) };
            memo.insert(b, r);
            r
        }
        go(self, b, gone, &mut Map::default())
    }

    pub(crate) fn decided(&mut self, b: Bool, known: Bool) -> Bool {
        self.given(b, known)
    }

    fn given(&mut self, mut b: Bool, known: Bool) -> Bool {
        for v in self.vars(b) {
            let x = self.mk(v, Bool::FALSE, Bool::TRUE);
            let nx = self.not(x);
            if self.implies(known, x) {
                b = self.restrict(b, v, true, &mut Map::default());
            } else if self.implies(known, nx) {
                b = self.restrict(b, v, false, &mut Map::default());
            }
        }
        b
    }
}

pub(crate) struct Reordered {
    b: Bools,
    from: Map<Bool, Bool>,
    back: Option<(Bools, Map<Bool, Bool>)>,
}

impl Reordered {
    pub(crate) fn new(of: &Bools) -> Self {
        Reordered {
            b: of.reversed(),
            from: Map::default(),
            back: None,
        }
    }

    pub(crate) fn import(&mut self, of: &Bools, x: Bool) -> Option<Bool> {
        let r = self.b.import(of, x, &mut self.from);
        if self.b.overflowed() {
            return None;
        }
        if cfg!(feature = "diagnostics") {
            let (back, memo) = self.back.get_or_insert_with(|| (of.same_nodes(), Map::default()));
            let again = back.import(&self.b, r, memo);
            assert!(
                back.overflowed() || again == x,
                "a lane boolean reordered for lowering is another function"
            );
        }
        Some(r)
    }

    pub(crate) fn node(&self, b: Bool) -> Option<(Atom, Bool, Bool)> {
        self.b.node(b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneExit {
    Jump(usize),
    Branch {
        when: Bool,
        taken: usize,
        not_taken: usize,
    },
    End,
    Indirect,
}

#[derive(Debug, Clone)]
pub struct Structured {
    pub reach: Vec<Bool>,
    pub exits: Vec<LaneExit>,
    pub wide: HashSet<usize>,
    pub wave_any: Vec<Option<bool>>,
    pub guards: Vec<Vec<Option<Bool>>>,
    pub active: HashSet<Value>,
    pub masks: HashMap<Value, Bool>,
    pub highs: HashMap<Value, Value>,
    paired_masks: Map<Key, Bool>,
    pub scc_some: HashMap<Value, Bool>,
    pub phi_masks: HashMap<Value, Vec<Bool>>,
    pub leaks: HashSet<usize>,
    pub revived: HashSet<(usize, usize)>,
    pub left: HashMap<usize, Bool>,
    pub bools: Bools,
}

impl Structured {
    pub(crate) fn mask_bits(&self, low: Value, high: Option<Value>) -> Option<Bool> {
        match high {
            Some(high) => self.paired_masks.get(&(low, high)),
            None => self.masks.get(&low),
        }
        .copied()
    }
}

pub fn live_quad_sources(program: &Program) -> HashSet<Value> {
    let mut sources = HashSet::new();
    for inst in program.blocks.iter().flat_map(|b| &b.insts) {
        if inst.name().starts_with("s_wqm_b") {
            sources.extend(inst.reads.iter().filter(|r| matches!(r.0, Reg::S(_))).map(|r| r.1));
        }
    }
    sources
}

thread_local! {
    static LIVE_QUADS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

pub fn without_live_quads<T>(f: impl FnOnce() -> T) -> T {
    let was = LIVE_QUADS.replace(false);
    let r = f();
    LIVE_QUADS.set(was);
    r
}

pub fn structure(program: &Program) -> Result<Structured, ShaderError> {
    structure_wide(program, &HashSet::new())
}

pub fn structure_wide(program: &Program, wide: &HashSet<usize>) -> Result<Structured, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: structurise");
    let mut l = Lanes::new(program)?;
    l.wide = wide.clone();
    loop {
        let execs = l.masks_in_order();
        let cond = l.paths()?;
        let (wrong, new_derived) = l.check_joins(&cond);
        if l.b.overflow {
            return Err(TOO_LARGE);
        }
        if wrong.is_empty() && new_derived.is_empty() {
            return l.finish(&execs, &cond);
        }
        l.unresolved.extend(wrong);
        l.derived_phis.extend(new_derived);
        l.reset();
    }
}

type Key = (Value, Value);

struct Lanes<'a> {
    p: &'a Program,
    order: Vec<usize>,
    index: Vec<usize>,
    incoming: Vec<Vec<(usize, bool)>>,
    defs: Map<Value, (usize, usize)>,
    phis: Map<Value, (usize, usize)>,
    unresolved: HashSet<Value>,
    derived_phis: HashSet<Value>,
    b: Bools,
    masks: Map<Key, Bool>,
    other: Map<Key, Bool>,
    seen: Vec<Key>,
    scc_lane: Map<Value, Bool>,
    joins: Vec<Join>,
    phi_joins: Vec<PhiJoin>,
    phi_join_ids: HashSet<Value>,
    first: Vec<Bool>,
    when: Vec<Option<Bool>>,
    active: HashSet<Value>,
    wide: HashSet<usize>,
    scc_every: HashSet<Value>,
    wave_any: Vec<Option<bool>>,
    left: Vec<Option<Bool>>,
    quad_sources: HashSet<Value>,
    scc_quad: Map<Value, Bool>,
}

struct Join {
    block: usize,
    id: Value,
    value: bool,
    derived: bool,
    args: Vec<Key>,
}

struct PhiJoin {
    block: usize,
    id: Value,
    derived: bool,
    args: Vec<Key>,
}

impl<'a> Lanes<'a> {
    fn new(p: &'a Program) -> Result<Self, ShaderError> {
        let n = p.blocks.len();
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut index = vec![usize::MAX; n];
        for (at, &b) in order.iter().enumerate() {
            index[b] = at;
        }
        if let Some((from, _)) = crate::ir::irreducible_edge(&p.blocks, &order, &index) {
            let offset = p.blocks[from].offset;
            return Err(ShaderError::Unsupported { offset, what: "irreducible control flow" });
        }
        let mut incoming = vec![Vec::new(); n];
        let mut defs = Map::default();
        let mut phis = Map::default();
        for (b, block) in p.blocks.iter().enumerate() {
            for (rank, s) in block.exit.successors().into_iter().enumerate() {
                incoming[s].push((b, rank == 0));
            }
            for (i, inst) in block.insts.iter().enumerate() {
                for &(_, value) in &inst.writes {
                    defs.insert(value, (b, i));
                }
            }
            for (i, phi) in block.phis.iter().enumerate() {
                phis.insert(phi.value, (b, i));
            }
        }
        let quad_sources = if LIVE_QUADS.get() { live_quad_sources(p) } else { HashSet::new() };
        Ok(Lanes {
            p,
            order,
            index,
            incoming,
            defs,
            phis,
            unresolved: HashSet::new(),
            derived_phis: HashSet::new(),
            b: Bools::new(),
            masks: Map::default(),
            other: Map::default(),
            seen: Vec::new(),
            scc_lane: Map::default(),
            joins: Vec::new(),
            phi_joins: Vec::new(),
            phi_join_ids: HashSet::new(),
            first: vec![Bool::FALSE; n],
            when: vec![None; n],
            active: HashSet::new(),
            wide: HashSet::new(),
            scc_every: HashSet::new(),
            wave_any: vec![None; n],
            left: vec![None; n],
            quad_sources,
            scc_quad: Map::default(),
        })
    }

    fn reset(&mut self) {
        self.b = Bools::new();
        self.masks.clear();
        self.other.clear();
        self.seen.clear();
        self.scc_lane.clear();
        self.scc_quad.clear();
        self.scc_every.clear();
        self.joins.clear();
        self.phi_joins.clear();
        self.phi_join_ids.clear();
        self.first.fill(Bool::FALSE);
        self.when.fill(None);
        self.wave_any.fill(None);
        self.left.fill(None);
        self.active.clear();
    }

    fn masks_in_order(&mut self) -> Vec<Vec<Option<Bool>>> {
        let p = self.p;
        let mut execs: Vec<Vec<Option<Bool>>> =
            p.blocks.iter().map(|block| vec![None; block.insts.len()]).collect();
        let entry_value =
            |reg: Reg| p.inputs.iter().find(|input| input.0 == reg).map(|input| input.1);
        if let Some(lo) = entry_value(Reg::S(EXEC)) {
            let hi = if p.wave64 { entry_value(Reg::S(EXEC + 1)).unwrap_or(lo) } else { lo };
            self.masks.insert((lo, hi), Bool::TRUE);
            self.active.insert(lo);
        }
        for at in 0..self.order.len() {
            let b = self.order[at];
            let block = &p.blocks[b];
            let mut entry = if at == 0 { Bool::TRUE } else { Bool::FALSE };
            for k in 0..self.incoming[b].len() {
                let (q, taken) = self.incoming[b][k];
                if self.index[q] < at {
                    let e = self.edge(self.first[q], q, taken);
                    entry = self.b.or(entry, e);
                }
            }
            self.first[b] = entry;
            for phi in &block.phis {
                if phi.reg == Reg::S(EXEC) {
                    self.active.insert(phi.value);
                }
            }
            let mut now = None;
            for (i, inst) in block.insts.iter().enumerate() {
                if inst.read(Reg::S(EXEC)).is_some() {
                    let e = self.exec_of(inst);
                    execs[b][i] = Some(e);
                    now = Some(e);
                }
                self.step(inst, now);
                if let Some(k) = self.pair_written(inst, EXEC) {
                    now = self.masks.get(&k).or_else(|| self.other.get(&k)).copied();
                }
            }
            match (block.exit, block.insts.last()) {
                (Exit::Branch { .. }, Some(last)) => {
                    self.when[b] = Some(self.branch_condition(last));
                    self.wave_any[b] = self.wave_decision(last);
                }
                (Exit::Jump(_), Some(last)) if last.name() == "s_cbranch_execz" => {
                    self.left[b] = Some(self.branch_condition(last));
                }
                _ => {}
            }
        }
        execs
    }

    fn edge(&mut self, c: Bool, q: usize, taken: bool) -> Bool {
        if self.wide.contains(&q) {
            return c;
        }
        match self.when[q] {
            Some(w) if taken => self.b.and(c, w),
            Some(w) => {
                let nw = self.b.not(w);
                self.b.and(c, nw)
            }
            None => c,
        }
    }

    fn check_joins(&mut self, cond: &[Bool]) -> (Vec<Value>, Vec<Value>) {
        let mut wrong = Vec::new();
        let mut new_derived = Vec::new();
        let mut seen_derived = HashSet::new();
        let mut j = 0;
        let mut p = 0;
        while j < self.joins.len() || p < self.phi_joins.len() {
            while j < self.joins.len() {
                let (block, id, value, was_derived) = (
                    self.joins[j].block,
                    self.joins[j].id,
                    self.joins[j].value,
                    self.joins[j].derived,
                );
                let mut failed = false;
                for (n, a) in self.joins[j].args.clone().into_iter().enumerate() {
                    let (q, taken) = self.incoming[block][n];
                    let e = self.edge(cond[q], q, taken);
                    let (mut m, d) = self.mask(a);
                    if !was_derived
                        && d
                        && !self.derived_phis.contains(&id)
                        && seen_derived.insert(id)
                    {
                        new_derived.push(id);
                    }
                    if !value {
                        m = self.b.not(m);
                    }
                    if !failed && !self.b.implies(e, m) {
                        wrong.push(id);
                        failed = true;
                    }
                }
                j += 1;
            }
            while p < self.phi_joins.len() {
                let (id, was_derived) = (self.phi_joins[p].id, self.phi_joins[p].derived);
                for a in self.phi_joins[p].args.clone() {
                    let (_, d) = self.mask(a);
                    if !was_derived
                        && d
                        && !self.derived_phis.contains(&id)
                        && seen_derived.insert(id)
                    {
                        new_derived.push(id);
                    }
                }
                p += 1;
            }
        }
        (wrong, new_derived)
    }

    fn finish(
        mut self,
        execs: &[Vec<Option<Bool>>],
        cond: &[Bool],
    ) -> Result<Structured, ShaderError> {
        let p = self.p;
        let joins = std::mem::take(&mut self.phi_joins);
        let marks = crate::ir::left(p);
        let mut phi_masks = HashMap::new();
        let mut brought = Vec::with_capacity(joins.len());
        for join in &joins {
            let mut edges = Vec::with_capacity(join.args.len());
            let mut carried = Vec::new();
            for (n, &arg) in join.args.iter().enumerate() {
                let (q, taken) = self.incoming[join.block][n];
                let e = self.edge(cond[q], q, taken);
                let (m, _) = self.mask(arg);
                if !marks.is_empty() {
                    carried.push(self.b.and(m, e));
                }
                edges.push(self.b.given(m, e));
            }
            brought.push(carried);
            phi_masks.insert(join.id, edges);
        }
        let mut guards = Vec::with_capacity(p.blocks.len());
        for (b, block) in p.blocks.iter().enumerate() {
            let mut row = Vec::with_capacity(block.insts.len());
            for (inst, &exec) in block.insts.iter().zip(&execs[b]) {
                let scalar = matches!(
                    inst.fields,
                    Fields::Sop { .. } | Fields::Sopp { .. } | Fields::Smem { .. }
                );
                row.push(match exec {
                    Some(e) if !scalar => {
                        (!self.b.implies(cond[b], e)).then(|| self.b.given(e, cond[b]))
                    }
                    _ => None,
                });
            }
            guards.push(row);
        }
        let mut exits = Vec::with_capacity(p.blocks.len());
        for (b, block) in p.blocks.iter().enumerate() {
            exits.push(match block.exit {
                Exit::Jump(to) => LaneExit::Jump(to),
                Exit::End => LaneExit::End,
                Exit::Indirect => LaneExit::Indirect,
                Exit::Branch { taken, not_taken } => {
                    let w = self.when[b].unwrap_or(Bool::FALSE);
                    LaneExit::Branch { when: self.b.given(w, cond[b]), taken, not_taken }
                }
            });
        }
        if self.b.overflow {
            return Err(TOO_LARGE);
        }
        self.drop_split_pairs();
        let marked = self.settle_marks(&marks, &joins, &brought, execs, cond);
        if !marks.is_empty() && self.b.overflow {
            return Err(TOO_LARGE);
        }
        let mut masks = HashMap::with_capacity(self.masks.len());
        let mut highs = HashMap::new();
        for (&(lo, hi), &m) in &self.masks {
            masks.insert(lo, m);
            if lo != hi {
                highs.insert(hi, lo);
            }
        }
        let scc_some = self
            .scc_lane
            .iter()
            .filter(|(scc, _)| !self.scc_every.contains(scc))
            .map(|(&scc, &m)| (scc, m))
            .collect();
        let paired_masks = if p.wave64 { self.masks } else { Map::default() };
        Ok(Structured {
            reach: cond.to_vec(),
            exits,
            wide: self.wide,
            wave_any: self.wave_any,
            guards,
            active: self.active,
            masks,
            highs,
            paired_masks,
            scc_some,
            phi_masks,
            leaks: marked.leaks,
            revived: marked.revived,
            left: marked.left,
            bools: self.b,
        })
    }

    fn drop_split_pairs(&mut self) {
        let mut high_of: Map<Value, Value> = Map::default();
        let mut split: Set<Value> = Set::default();
        for &(lo, hi) in self.masks.keys().chain(self.other.keys()).chain(&self.seen) {
            if *high_of.entry(lo).or_insert(hi) != hi {
                split.insert(lo);
            }
        }
        if !split.is_empty() {
            self.masks.retain(|k, _| !split.contains(&k.0));
            self.active.retain(|v| !split.contains(v));
        }
    }

    fn mask(&mut self, k: Key) -> (Bool, bool) {
        if let Some(&m) = self.masks.get(&k) {
            return (m, true);
        }
        if let Some(&m) = self.other.get(&k) {
            return (m, false);
        }
        let (m, derived) = match self.join(k) {
            Some(joined) => joined,
            None => self.written_mask(k),
        };
        if derived {
            self.masks.insert(k, m);
        } else {
            self.other.insert(k, m);
        }
        (m, derived)
    }

    fn paths(&mut self) -> Result<Vec<Bool>, ShaderError> {
        let mut cond = vec![Bool::FALSE; self.p.blocks.len()];
        cond[self.order[0]] = Bool::TRUE;
        for _ in 0..MAX_ROUNDS {
            let mut changed = false;
            for at in 1..self.order.len() {
                let s = self.order[at];
                let mut c = Bool::FALSE;
                for k in 0..self.incoming[s].len() {
                    let (q, taken) = self.incoming[s][k];
                    let mut x = self.edge(cond[q], q, taken);
                    if at <= self.index[q] {
                        x = self.b.forget_where(x, &|born| born >= at);
                    }
                    c = self.b.or(c, x);
                }
                if c != cond[s] {
                    cond[s] = c;
                    changed = true;
                }
            }
            if self.b.overflow {
                return Err(TOO_LARGE);
            }
            if !changed {
                return Ok(cond);
            }
        }
        Err(ShaderError::Isa { offset: 0, reason: "lane conditions do not settle" })
    }
}

#[cfg(test)]
impl Bools {
    pub(crate) fn variables(&self) -> Vec<(Atom, usize)> {
        self.atoms.iter().copied().zip(self.born.iter().copied()).collect()
    }

    pub(crate) fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

mod marks;
mod masks;
mod step;

#[cfg(test)]
mod contract_tests;
