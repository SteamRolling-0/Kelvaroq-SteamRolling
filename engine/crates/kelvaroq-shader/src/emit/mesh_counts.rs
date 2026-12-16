// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use super::super::bitcode::{Attr, Bin, V, pred};
use super::super::{FIRED, fired};
use super::early_outputs::ENTRY;
use super::{FIRST_FORCED, FIRST_REFUSED, Lower, NEEDS, ROUNDS, Why};
use crate::gfx10::{Fields, Operand};
use crate::io::Input;
use crate::ir::{Exit, M0, Program, Reg, Value};

thread_local! {
    static OFF: Cell<bool> = const { Cell::new(false) };
    static TAKEN: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_MESH_EXACT_COUNTS: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(crate) fn mesh_exact_counts() -> bool {
    if OFF.get() {
        return false;
    }
    #[cfg(test)]
    if let Some(on) = TEST_MESH_EXACT_COUNTS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse(std::env::var("KELVAROQ_MESH_EXACT_COUNTS").ok().as_deref()))
}

pub(crate) fn parse(value: Option<&str>) -> bool {
    !value
        .map(|v| v.trim().to_ascii_lowercase())
        .is_some_and(|v| v == "0" || v == "off")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Count {
    Value(Value),
    Fixed(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) block: usize,
    pub(crate) vertices: Count,
    pub(crate) primitives: Count,
    pub(crate) after: Vec<bool>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Uniform {
    pub(crate) entry: HashSet<Value>,
    pub(crate) group: Option<Value>,
}

impl Uniform {
    pub(crate) fn of(params: impl IntoIterator<Item = Value>, inputs: &[(Value, Input)]) -> Self {
        let mut entry: HashSet<Value> = params.into_iter().collect();
        let mut group = None;
        for &(v, input) in inputs {
            match input {
                Input::GroupId(_) => {
                    entry.insert(v);
                }
                Input::MeshGroup => group = Some(v),
                _ => {}
            }
        }
        Uniform { entry, group }
    }
}

const SHAPE: Why = "an allocation request of another shape";

pub(crate) fn plan(
    p: &Program,
    exports: &HashSet<usize>,
    uniform: &Uniform,
    alloc_req: u16,
) -> Result<Plan, Why> {
    let requests: Vec<(usize, usize)> = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, blk)| {
            blk.insts
                .iter()
                .enumerate()
                .map(move |(i, inst)| (b, i, inst))
        })
        .filter(|(_, _, inst)| {
            inst.name() == "s_sendmsg"
                && matches!(inst.fields, Fields::Sopp { imm } if imm & 0xF == alloc_req)
        })
        .map(|(b, i, _)| (b, i))
        .collect();
    let &[(a, ri)] = &requests[..] else {
        return Err("not one allocation request");
    };
    let mut def: HashMap<Value, (usize, usize)> = HashMap::new();
    let mut phi_of: HashMap<Value, (usize, usize)> = HashMap::new();
    for (b, blk) in p.blocks.iter().enumerate() {
        for (i, inst) in blk.insts.iter().enumerate() {
            for &(_, w) in &inst.writes {
                def.insert(w, (b, i));
            }
        }
        for (k, phi) in blk.phis.iter().enumerate() {
            phi_of.insert(phi.value, (b, k));
        }
    }
    let inst_at = |(b, i): (usize, usize)| &p.blocks[b].insts[i];
    let operand = |inst: &crate::ir::Inst, k: usize| -> Option<Count> {
        let Fields::Sop { src, .. } = &inst.fields else {
            return None;
        };
        match *src.get(k)? {
            Operand::Scalar { code, dwords: 1 } => inst.read(Reg::S(code)).map(Count::Value),
            Operand::Const(c @ 128..=192) => Some(Count::Fixed(u32::from(c - 128))),
            Operand::Literal(x) => Some(Count::Fixed(x)),
            _ => None,
        }
    };
    let moves = |c: Count| -> Count {
        let mut c = c;
        for _ in 0..64 {
            let Count::Value(v) = c else { break };
            match def.get(&v).map(|&s| inst_at(s)) {
                Some(inst) if inst.name() == "s_mov_b32" => match operand(inst, 0) {
                    Some(w) => c = w,
                    None => break,
                },
                _ => break,
            }
        }
        c
    };
    let m0 = inst_at((a, ri)).read(Reg::S(M0)).ok_or(SHAPE)?;
    let Count::Value(m0) = moves(Count::Value(m0)) else {
        return Err(SHAPE);
    };
    let or = def.get(&m0).map(|&s| inst_at(s)).ok_or(SHAPE)?;
    if or.name() != "s_or_b32" {
        return Err(SHAPE);
    }
    let sides = [operand(or, 0).ok_or(SHAPE)?, operand(or, 1).ok_or(SHAPE)?].map(moves);
    let shifted = |c: Count| -> Option<Count> {
        let Count::Value(v) = c else { return None };
        let inst = def.get(&v).map(|&s| inst_at(s))?;
        let Fields::Sop { src, .. } = &inst.fields else {
            return None;
        };
        let by_12 = matches!(src.get(1), Some(Operand::Const(140) | Operand::Literal(12)));
        (inst.name() == "s_lshl_b32" && by_12)
            .then(|| operand(inst, 0))
            .flatten()
            .map(moves)
    };
    let (vertices, primitives) = match (shifted(sides[0]), shifted(sides[1])) {
        (None, Some(pr)) => (sides[0], pr),
        (Some(pr), None) => (sides[1], pr),
        _ => return Err(SHAPE),
    };
    let alike = |c: Count| match c {
        Count::Fixed(_) => true,
        Count::Value(v) => Uniformity::new(p, &def, &phi_of, uniform).holds(v),
    };
    if !alike(vertices) || !alike(primitives) {
        return Err("counts that may differ in the group");
    }
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    for (n, &b) in order.iter().enumerate() {
        index[b] = n;
    }
    let idom = crate::ir::idoms(&p.blocks, &order, &index);
    let makers: Vec<usize> = [vertices, primitives]
        .into_iter()
        .filter_map(|c| match c {
            Count::Value(v) => def
                .get(&v)
                .map(|d| d.0)
                .or_else(|| phi_of.get(&v).map(|d| d.0)),
            Count::Fixed(_) => None,
        })
        .collect();
    if makers.contains(&a) {
        return Err(SHAPE);
    }
    let dominates = |d: usize, mut b: usize| loop {
        if b == d {
            break true;
        }
        let up = idom.get(b).copied().unwrap_or(usize::MAX);
        if up == usize::MAX || up == b {
            break false;
        }
        b = up;
    };
    let mut d = idom.get(a).copied().unwrap_or(usize::MAX);
    if d == usize::MAX || d == a {
        return Err("a request in the entry block");
    }
    loop {
        if !makers.iter().all(|&m| dominates(m, d)) {
            return Err("counts made below every block all threads run");
        }
        let Err(why) = runs_once_before_outputs(p, exports, d) else {
            break;
        };
        let up = idom[d];
        if up == d || up == usize::MAX {
            return Err(why);
        }
        d = up;
    }
    let after = (0..p.blocks.len())
        .map(|b| b != d && index[b] != usize::MAX && dominates(d, b))
        .collect();
    Ok(Plan {
        block: d,
        vertices,
        primitives,
        after,
    })
}

fn runs_once_before_outputs(p: &Program, exports: &HashSet<usize>, d: usize) -> Result<(), Why> {
    let without_d = reached(p, 0, d);
    if exports.contains(&d) || exports.iter().any(|&e| without_d[e]) {
        return Err("an output written before the counts");
    }
    let ends = |b: usize| matches!(p.blocks[b].exit, Exit::End | Exit::Indirect);
    if (0..p.blocks.len()).any(|b| without_d[b] && ends(b)) {
        return Err("counts in a block not every thread runs");
    }
    let mut again = vec![false; p.blocks.len()];
    let mut work = p.blocks[d].exit.successors();
    while let Some(b) = work.pop() {
        if b == d {
            return Err("counts in a loop");
        }
        if !std::mem::replace(&mut again[b], true) {
            work.extend(p.blocks[b].exit.successors());
        }
    }
    Ok(())
}

fn reached(p: &Program, from: usize, avoid: usize) -> Vec<bool> {
    let mut seen = vec![false; p.blocks.len()];
    if from == avoid {
        return seen;
    }
    let mut work = vec![from];
    seen[from] = true;
    while let Some(b) = work.pop() {
        for s in p.blocks[b].exit.successors() {
            if s != avoid && !seen[s] {
                seen[s] = true;
                work.push(s);
            }
        }
    }
    seen
}

struct Uniformity<'p> {
    p: &'p Program,
    def: &'p HashMap<Value, (usize, usize)>,
    phi_of: &'p HashMap<Value, (usize, usize)>,
    uniform: &'p Uniform,
    writes_memory: bool,
    known: HashMap<Value, bool>,
}

impl<'p> Uniformity<'p> {
    fn new(
        p: &'p Program,
        def: &'p HashMap<Value, (usize, usize)>,
        phi_of: &'p HashMap<Value, (usize, usize)>,
        uniform: &'p Uniform,
    ) -> Self {
        let writes_memory = p.blocks.iter().flat_map(|b| &b.insts).any(|i| {
            let n = i.name();
            matches!(
                i.fields,
                Fields::Buffer { .. }
                    | Fields::Image { .. }
                    | Fields::Flat { .. }
                    | Fields::Smem { .. }
            ) && (n.contains("store") || n.contains("atomic"))
                || matches!(i.fields, Fields::Ds { gds: true, .. })
        });
        Uniformity {
            p,
            def,
            phi_of,
            uniform,
            writes_memory,
            known: HashMap::new(),
        }
    }

    fn holds(&mut self, v: Value) -> bool {
        self.of(v, 0)
    }

    fn of(&mut self, v: Value, depth: u32) -> bool {
        if let Some(&k) = self.known.get(&v) {
            return k;
        }
        self.known.insert(v, false);
        let r = depth < 256 && self.made_alike(v, depth);
        self.known.insert(v, r);
        r
    }

    fn made_alike(&mut self, v: Value, depth: u32) -> bool {
        if self.uniform.entry.contains(&v) {
            return true;
        }
        let p = self.p;
        if let Some(&(b, k)) = self.phi_of.get(&v) {
            let args = &p.blocks[b].phis[k].args;
            let first = args.first().copied();
            return first.is_some_and(|f| args.iter().all(|&x| x == f) && self.of(f, depth + 1));
        }
        let Some(&(b, i)) = self.def.get(&v) else {
            return false;
        };
        let inst = &p.blocks[b].insts[i];
        let name = inst.name();
        match &inst.fields {
            Fields::Valu(_) if name == "v_readfirstlane_b32" => {
                let group = self.uniform.group;
                inst.reads
                    .iter()
                    .any(|&(r, x)| matches!(r, Reg::V(_)) && Some(x) == group)
            }
            Fields::Sop { src, .. } => {
                let own = name.starts_with("s_getreg")
                    || name.starts_with("s_setreg")
                    || name.starts_with("s_get_waveid")
                    || name.starts_with("s_memtime")
                    || name.starts_with("s_memrealtime")
                    || name.starts_with("s_getpc")
                    || name.contains("exec");
                let special = src
                    .iter()
                    .any(|o| matches!(o, Operand::Const(235..=239 | 251..=254)));
                if own || special {
                    return false;
                }
                let reads: Vec<Value> = inst.reads.iter().map(|r| r.1).collect();
                reads.into_iter().all(|x| self.of(x, depth + 1))
            }
            Fields::Smem { .. }
                if !self.writes_memory
                    && (name.starts_with("s_load") || name.starts_with("s_buffer_load")) =>
            {
                let reads: Vec<Value> = inst.reads.iter().map(|r| r.1).collect();
                reads.into_iter().all(|x| self.of(x, depth + 1))
            }
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Counts {
    pub(crate) plan: Option<Plan>,
    pub(crate) live: Option<(V, V)>,
    call: Option<usize>,
    calls: u32,
    writes: Vec<(usize, bool)>,
}

impl Counts {
    pub(crate) fn of(
        p: &Program,
        exports: &HashSet<usize>,
        uniform: &Uniform,
        alloc_req: u16,
    ) -> Self {
        let plan = if mesh_exact_counts() {
            plan(p, exports, uniform, alloc_req).ok()
        } else {
            None
        };
        Counts {
            plan,
            ..Default::default()
        }
    }

    pub(crate) fn store_at(&self, (b, i): (usize, usize)) -> bool {
        match &self.plan {
            None => true,
            Some(plan) => i != ENTRY && plan.after.get(b).copied().unwrap_or(false),
        }
    }
}

impl Lower<'_> {
    pub(super) fn mesh_counts_hold(&mut self) {
        if !self.left.is_empty() {
            self.counts.plan = None;
        }
        TAKEN.set(self.counts.plan.is_some());
    }

    pub(super) fn mesh_counted(&mut self) {
        self.counts.call = Some(self.cur);
        self.counts.calls += 1;
    }

    pub(super) fn mesh_wrote(&mut self) {
        let after = self.counts.calls > 0;
        self.counts.writes.push((self.cur, after));
    }

    pub(super) fn mesh_count_guard(
        &mut self,
        flat: V,
        primitive: bool,
        guard: Option<V>,
    ) -> Option<V> {
        let Some((v, p)) = self.counts.live else {
            return guard;
        };
        let c = self.cur;
        let inside = self
            .s
            .m
            .cmp(c, pred::IULT, flat, if primitive { p } else { v });
        Some(match guard {
            Some(g) => self.s.m.bin(c, Bin::And, g, inside),
            None => inside,
        })
    }

    pub(super) fn mesh_count_cull(&mut self, culled: V, indices: [V; 3]) -> V {
        let Some((v, _)) = self.counts.live else {
            return culled;
        };
        let c = self.cur;
        let mut culled = culled;
        for i in indices {
            let past = self.s.m.cmp(c, pred::IUGE, i, v);
            culled = self.s.m.bin(c, Bin::Or, culled, past);
        }
        culled
    }

    pub(super) fn mesh_counts_at(&mut self) -> Result<(), Why> {
        let Some(plan) = self.counts.plan.clone() else {
            return Ok(());
        };
        let mesh = self.s.mesh.ok_or("mesh counts outside a mesh program")?;
        let v = self.mesh_count(plan.vertices, mesh.max_vertices)?;
        let p = self.mesh_count(plan.primitives, mesh.max_primitives)?;
        let void = self.s.t.void;
        self.s.op(
            self.cur,
            "setMeshOutputCounts",
            Attr::NoUnwind,
            void,
            168,
            &[v, p],
        );
        self.mesh_counted();
        self.counts.live = Some((v, p));
        self.mesh_cull_slots(mesh, p, true);
        fired("MESH-COUNTS");
        Ok(())
    }

    fn mesh_count(&mut self, c: Count, max: u32) -> Result<V, Why> {
        let x = match c {
            Count::Fixed(k) => return Ok(self.s.m.i32(k.min(max))),
            Count::Value(v) => self.i32_of(v)?,
        };
        let (cur, m) = (self.cur, self.s.m.i32(max));
        let below = self.s.m.cmp(cur, pred::IULT, x, m);
        Ok(self.s.m.select(cur, below, x, m))
    }

    pub(super) fn mesh_counts_check(&self) -> Result<(), Why> {
        if self.counts.plan.is_none() {
            return Ok(());
        }
        let Some(call) = self.counts.call.filter(|_| self.counts.calls == 1) else {
            return Err("mesh counts not made once");
        };
        let before = self.s.m.reached_avoiding(call);
        let bad = self.counts.writes.iter().any(|&(b, after)| {
            if b == call {
                !after
            } else {
                before.get(b).copied().unwrap_or(true)
            }
        });
        if bad {
            return Err("a mesh output written before its counts");
        }
        Ok(())
    }
}

pub(crate) struct Fallback {
    notes: Option<(Vec<&'static str>, Vec<usize>, [bool; 3])>,
    off: bool,
}

impl Fallback {
    pub(crate) fn new(mesh: bool) -> Self {
        let armed = mesh && mesh_exact_counts();
        let notes = armed.then(|| {
            (
                FIRED.with_borrow(Vec::clone),
                NEEDS.with_borrow(Vec::clone),
                [ROUNDS.get(), FIRST_REFUSED.get(), FIRST_FORCED.get()],
            )
        });
        Fallback { notes, off: false }
    }

    pub(crate) fn attempt(&self) {
        TAKEN.set(false);
    }

    pub(crate) fn again(&mut self) -> bool {
        if !TAKEN.take() {
            return false;
        }
        let Some((notes, needs, [rounds, refused, forced])) = self.notes.take() else {
            return false;
        };
        FIRED.set(notes);
        NEEDS.set(needs);
        ROUNDS.set(rounds);
        FIRST_REFUSED.set(refused);
        FIRST_FORCED.set(forced);
        fired("MESH-COUNTS-BACK");
        OFF.set(true);
        self.off = true;
        true
    }
}

impl Drop for Fallback {
    fn drop(&mut self) {
        if self.off {
            OFF.set(false);
        }
    }
}
