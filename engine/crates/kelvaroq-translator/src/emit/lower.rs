// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use super::UserData;
use super::bitcode::{Attr, Bin, Cast, Rmw, Term, V, pred};
use super::container::SigElement;
use super::shader::{Shader, flags};
use crate::ShaderError;
use crate::gfx10::{Dpp, Fields, NULL, Operand, Valu};
use crate::io::{Barycentric, Input, Interp};
use crate::ir::{EXEC, Exit, Inst, Program, Reg, Value};
use crate::native::{HwStage, ResourceType, RootType, StageIo, UsedResource};
use crate::resource::{Resources, Role, Site, Source};
use crate::structure::{Atom, Bool, LaneExit, Structured};

#[path = "intersect.rs"]
pub(super) mod intersect;
#[path = "rayquery.rs"]
pub(super) mod rayquery;
#[path = "uniform_heap.rs"]
pub(super) mod uniform_heap;
#[path = "halves.rs"]
mod halves;
#[path = "narrow16.rs"]
mod narrow16;
#[path = "fops.rs"]
mod fops;
#[path = "../../../kelvaroq-shader/src/emit/native_float.rs"]
mod native_float;
#[cfg(test)]
#[path = "f16_fma_tests.rs"]
mod f16_fma_tests;
#[path = "min_max.rs"]
mod min_max;
#[cfg(test)]
#[path = "min_max_tests.rs"]
mod min_max_tests;
#[cfg(test)]
#[path = "mad64_tests.rs"]
mod mad64_tests;
#[cfg(test)]
mod contract_tests;

mod attempt;
mod buffers;
mod construct;
mod dispatch;
mod direct;
mod early_outputs;
mod exits;
mod group_memory;
mod half_ops;
mod images;
mod integer_ops;
mod joins;
mod masks;
mod scalar_memory;
mod scalar_ops;
mod stage_io;
mod state;
mod values;
mod vector_ops;
mod wave_sections;
mod writes;

use half_ops::round16;
pub(super) use integer_ops::CLASS_RUNS;
pub(super) use masks::reads_mask_as_data;
use stage_io::{PackedLayout, interp_mode};
pub(crate) use state::{Lowered, Parts};
use state::{Gone, Lower, Span, Stop};
pub(super) use early_outputs::take_tally as take_early_tally;
#[cfg(test)]
pub(super) use early_outputs::TEST_EARLY_FIRST;
pub(super) use wave_sections::wave_local;

type Why = &'static str;

#[derive(Debug, Clone, Copy)]
enum Eval {
    Mode(u8),
    Weights {
        p0: bool,
        i: Option<V>,
        j: Option<V>,
    },
}

#[derive(Debug, Clone, Copy)]
enum Val {
    I32(V),
    Bit(V),
    Missing(Why),
}

pub(crate) fn lower(parts: &Parts) -> Result<Lowered, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: lower");
    let mut bad = HashMap::new();
    let (mut ask, mut together, mut wavewise) = (HashSet::new(), HashSet::new(), HashSet::new());
    let mut early = early_outputs::Fallback::new(parts.native.stage == HwStage::Ms);
    loop {
        LIVE_QUADS.set([0; 2]);
        HAZARDS.set(0);
        early.attempt();
        match Lower::new(parts, &bad, &ask, &together, &wavewise).run() {
            Ok(l) => return Ok(l),
            Err(Stop::Retry(v, why)) => {
                if bad.insert(v, why).is_some() {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a phi that does not settle",
                    });
                }
            }
            Err(Stop::Ask(sites, held, own)) => {
                let before = ask.len() + together.len() + wavewise.len();
                ask.extend(sites);
                together.extend(held);
                wavewise.extend(own);
                if ask.len() + together.len() + wavewise.len() == before {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "branches left out that do not settle",
                    });
                }
            }
            Err(Stop::Fail(_)) if early.again() => {
                bad.clear();
                ask.clear();
                together.clear();
                wavewise.clear();
            }
            Err(Stop::Fail(e)) => return Err(e),
        }
    }
}

const TWO_PI: f32 = std::f32::consts::TAU;
const GS_ALLOC_REQ: u16 = 9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ClassPlan {
    Constant(bool),
    Special(u32, bool),
    Runs { magnitude: bool, runs: Vec<(u32, u32)> },
}

pub(super) fn class_plan(mask: u32) -> ClassPlan {
    let mask = mask & 0x3FF;
    match mask {
        0 => return ClassPlan::Constant(false),
        0x3FF => return ClassPlan::Constant(true),
        _ => {}
    }
    for (op, set) in [(8, 0x003), (9, 0x204), (10, 0x1F8), (11, 0x108)] {
        if mask == set || mask == !set & 0x3FF {
            return ClassPlan::Special(op, mask != set);
        }
    }
    let taken = |class: u32| mask >> class & 1 != 0;
    let runs = |n: usize, around: bool| {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for &(first, last, class) in &CLASS_RUNS[..n] {
            if !taken(class) {
                continue;
            }
            match runs.last_mut() {
                Some(r) if r.1.wrapping_add(1) == first => r.1 = last,
                _ => runs.push((first, last)),
            }
        }
        if around && runs.len() > 1 && runs[runs.len() - 1].1 == u32::MAX && runs[0].0 == 0 {
            let (first, _) = runs.pop().expect("two runs");
            runs[0].0 = first;
        }
        runs
    };
    let cost = |runs: &[(u32, u32)], top: u32| -> usize {
        runs.iter().map(|&(f, l)| if f == l || f == 0 || l == top { 1 } else { 2 }).sum::<usize>() + runs.len() - 1
    };
    let whole = runs(12, true);
    let even = (2..=5).all(|k| taken(k) == taken(11 - k));
    if even {
        let half = runs(6, false);
        if 1 + cost(&half, 0x7FFF_FFFF) < cost(&whole, u32::MAX) {
            return ClassPlan::Runs { magnitude: true, runs: half };
        }
    }
    ClassPlan::Runs { magnitude: false, runs: whole }
}

pub(super) fn writes_a_uav(inst: &Inst) -> bool {
    let name = inst.name();
    let writes = name.contains("store") || name.contains("atomic");
    writes
        && match inst.fields {
            Fields::Image { .. } | Fields::Buffer { .. } => true,
            Fields::Flat { .. } => name.starts_with("global_"),
            _ => false,
        }
}

struct Readers {
    phis: HashMap<Value, Vec<Value>>,
    insts: HashMap<Value, Vec<Site>>,
    taken: HashMap<Site, HashSet<Site>>,
}

impl Readers {
    fn of(p: &Program, res: &Resources) -> Self {
        let mut r = Readers {
            phis: HashMap::new(),
            insts: HashMap::new(),
            taken: HashMap::new(),
        };
        for (b, block) in p.blocks.iter().enumerate() {
            for phi in &block.phis {
                for &a in &phi.args {
                    r.phis.entry(a).or_default().push(phi.value);
                }
            }
            for (i, at) in block.insts.iter().enumerate() {
                for &(_, v) in &at.reads {
                    r.insts.entry(v).or_default().push((b, i));
                }
            }
        }
        for d in &res.descriptors {
            for leaf in d.source.leaves() {
                if let Source::Loaded { load, .. } | Source::Fetched { load, .. } = leaf {
                    r.taken.entry(*load).or_default().insert(d.site);
                }
            }
        }
        r
    }

    fn uses(p: &Program) -> Self {
        let mut r = Readers {
            phis: HashMap::new(),
            insts: HashMap::new(),
            taken: HashMap::new(),
        };
        for (b, block) in p.blocks.iter().enumerate() {
            for phi in &block.phis {
                for &a in &phi.args {
                    r.phis.entry(a).or_default().push(phi.value);
                }
            }
            for (i, at) in block.insts.iter().enumerate() {
                for &(_, v) in &at.reads {
                    r.insts.entry(v).or_default().push((b, i));
                }
            }
        }
        r
    }
}

const ROUNDINGS: &[&str] = &[
    "v_ceil_f32",
    "v_floor_f32",
    "v_trunc_f32",
    "v_rndne_f32",
    "v_fract_f32",
    "v_cvt_i32_f32",
    "v_cvt_u32_f32",
    "v_cvt_flr_i32_f32",
    "v_cvt_rpi_i32_f32",
];

const MOVES: &[&str] = &["v_mov_b32", "v_cndmask_b32", "v_readfirstlane_b32", "v_readlane_b32", "s_mov_b32", "s_cselect_b32"];

const CARRIERS: &[&str] = &[
    "v_mul_f32",
    "v_mul_legacy_f32",
    "v_add_f32",
    "v_sub_f32",
    "v_subrev_f32",
    "v_mac_f32",
    "v_mac_legacy_f32",
    "v_fmac_f32",
    "v_fmac_legacy_f32",
    "v_mad_f32",
    "v_mad_legacy_f32",
    "v_madak_f32",
    "v_madmk_f32",
    "v_fma_f32",
    "v_fma_legacy_f32",
    "v_fmaak_f32",
    "v_fmamk_f32",
    "v_min_f32",
    "v_max_f32",
    "v_min3_f32",
    "v_max3_f32",
    "v_med3_f32",
];

fn rounding_reads(p: &Program, readers: &Readers, inst: &Inst) -> bool {
    let mut seen: HashMap<Value, u32> = HashMap::new();
    let mut work: Vec<(Value, u32)> = inst.writes.iter().filter(|w| matches!(w.0, Reg::V(_))).map(|w| (w.1, 0)).collect();
    while let Some((v, carried)) = work.pop() {
        if seen.get(&v).is_some_and(|&c| c <= carried) {
            continue;
        }
        seen.insert(v, carried);
        work.extend(readers.phis.get(&v).into_iter().flatten().map(|&phi| (phi, carried)));
        for &(b, i) in readers.insts.get(&v).into_iter().flatten() {
            let at = &p.blocks[b].insts[i];
            let operands = crate::ir::operand_reads(p, at);
            if !at.reads.iter().any(|r| r.1 == v && operands.contains(&r.0)) {
                continue;
            }
            let name = at.name();
            let next = if ROUNDINGS.contains(&name) {
                return true;
            } else if MOVES.contains(&name) {
                carried
            } else if CARRIERS.contains(&name) && carried == 0 {
                1
            } else {
                continue;
            };
            work.extend(at.writes.iter().filter(|w| matches!(w.0, Reg::V(_) | Reg::S(_))).map(|w| (w.1, next)));
        }
    }
    false
}

pub fn reciprocal_census(p: &Program) -> [u32; 2] {
    let readers = Readers::uses(p);
    let mut n = [0; 2];
    for inst in p.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.name() == "v_rcp_f32") {
        n[0] += 1;
        n[1] += u32::from(rounding_reads(p, &readers, inst));
    }
    n
}

pub(super) const RCP_TOP: u32 = 251;

pub(super) const LOOP_LIMIT: u32 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaskData {
    Console,
    Host,
    None,
}

pub(super) const LANE_MASK: Why = "a lane mask read as data";
pub(super) const MASK_ELSEWHERE: Why = "a lane mask holding lanes elsewhere read as data";

pub(super) fn all_lane_blocks(st: &Structured) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let mut all = vec![true; n];
    for (_, region) in lane_regions(st)? {
        for b in (0..n).filter(|&b| region[b]) {
            all[b] = false;
        }
    }
    Some(all)
}

pub(super) fn lane_regions(st: &Structured) -> Option<Vec<(usize, Vec<bool>)>> {
    branch_regions(st, false)
}

pub(super) fn branch_regions(st: &Structured, every: bool) -> Option<Vec<(usize, Vec<bool>)>> {
    let n = st.exits.len();
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (b, e) in st.exits.iter().enumerate() {
        match *e {
            LaneExit::Jump(t) => succ[b].push(t),
            LaneExit::Branch { taken, not_taken, .. } => {
                succ[b].push(taken);
                succ[b].push(not_taken);
            }
            LaneExit::End => {}
            LaneExit::Indirect => return None,
        }
    }
    let words = n.div_ceil(64);
    let full = vec![u64::MAX; words];
    let mut pdom: Vec<Vec<u64>> = (0..n).map(|b| if succ[b].is_empty() { let mut v = vec![0; words]; v[b / 64] |= 1 << (b % 64); v } else { full.clone() }).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev() {
            if succ[b].is_empty() {
                continue;
            }
            let mut v = full.clone();
            for &t in &succ[b] {
                for w in 0..words {
                    v[w] &= pdom[t][w];
                }
            }
            v[b / 64] |= 1 << (b % 64);
            if v != pdom[b] {
                pdom[b] = v;
                changed = true;
            }
        }
    }
    let mut regions = Vec::new();
    for (d, e) in st.exits.iter().enumerate() {
        let LaneExit::Branch { when, .. } = *e else { continue };
        if !every && (st.wide.contains(&d) || st.bools.support(when).iter().all(|a| matches!(a, Atom::Uniform(_)))) {
            continue;
        }
        let own = CONSOLE_BRANCHES.get();
        let mut seen = vec![false; n];
        let mut stack: Vec<usize> = succ[d].clone();
        while let Some(b) = stack.pop() {
            if seen[b] || !(own && b == d) && pdom[d][b / 64] >> (b % 64) & 1 == 1 {
                continue;
            }
            seen[b] = true;
            stack.extend(succ[b].iter().copied());
        }
        if own && seen[d] {
            seen[d] = true;
            let reach = |from: usize, inside: Option<&[bool]>, back: bool| {
                let mut r = vec![false; n];
                let mut stack = vec![from];
                while let Some(b) = stack.pop() {
                    if std::mem::replace(&mut r[b], true) || inside.is_some_and(|i| !i[b]) {
                        continue;
                    }
                    if back {
                        stack.extend((0..n).filter(|&q| succ[q].contains(&b)));
                    } else {
                        stack.extend(succ[b].iter().copied());
                    }
                }
                r
            };
            let LaneExit::Branch { taken, not_taken, .. } = *e else { unreachable!() };
            let sides = match st.wave_any.get(d).copied().flatten() {
                Some(true) => vec![taken],
                Some(false) => vec![not_taken],
                None => vec![taken, not_taken],
            };
            let before = reach(d, None, true);
            for side in sides {
                if seen[side] && reach(side, Some(&seen), false)[d] {
                    continue;
                }
                let after = reach(side, None, false);
                for b in 0..n {
                    seen[b] |= after[b] && before[b];
                }
            }
        }
        regions.push((d, seen));
    }
    Some(regions)
}

pub(super) fn own_loop_tests(st: &Structured) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let succ = |b: usize| -> Vec<usize> {
        match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch { taken, not_taken, .. } => vec![taken, not_taken],
            LaneExit::End | LaneExit::Indirect => Vec::new(),
        }
    };
    let mut tests = vec![false; n];
    for (d, region) in lane_regions(st)? {
        let next: Vec<usize> = (0..n).filter(|&b| b == d || region[b]).flat_map(succ).collect();
        let again = region[d] || next.contains(&d);
        let rejoin = next.iter().any(|&b| b != d && !region[b]);
        tests[d] = again && rejoin;
    }
    Some(tests)
}

pub(super) fn quad_blocks(st: &Structured) -> Option<Vec<bool>> {
    let n = st.exits.len();
    let by_quad = |d: usize, when: Bool| {
        st.wide.contains(&d)
            || st.bools.support(when).iter().all(|a| matches!(a, Atom::Uniform(_) | Atom::Quad(_) | Atom::QuadLive(_)))
    };
    let kill = |when: Bool| st.bools.support(when).iter().any(|a| matches!(a, Atom::QuadLive(_)));
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (b, e) in st.exits.iter().enumerate() {
        match *e {
            LaneExit::Jump(t) => succ[b].push(t),
            LaneExit::Branch { when, taken, not_taken } if by_quad(b, when) && kill(when) => {
                let leaves = |t: usize| matches!(st.exits[t], LaneExit::End);
                match (leaves(taken), leaves(not_taken)) {
                    (true, false) => succ[b].push(not_taken),
                    (false, true) => succ[b].push(taken),
                    _ => succ[b].extend([taken, not_taken]),
                }
            }
            LaneExit::Branch { taken, not_taken, .. } => succ[b].extend([taken, not_taken]),
            LaneExit::End => {}
            LaneExit::Indirect => return None,
        }
    }
    let words = n.div_ceil(64);
    let full = vec![u64::MAX; words];
    let mut pdom: Vec<Vec<u64>> = (0..n)
        .map(|b| {
            let mut v = if succ[b].is_empty() { vec![0; words] } else { full.clone() };
            v[b / 64] |= 1 << (b % 64);
            v
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev().filter(|&b| !succ[b].is_empty()) {
            let mut v = full.clone();
            for &t in &succ[b] {
                for w in 0..words {
                    v[w] &= pdom[t][w];
                }
            }
            v[b / 64] |= 1 << (b % 64);
            if v != pdom[b] {
                pdom[b] = v;
                changed = true;
            }
        }
    }
    let mut whole = vec![true; n];
    for (d, e) in st.exits.iter().enumerate() {
        let LaneExit::Branch { when, .. } = *e else { continue };
        if by_quad(d, when) {
            continue;
        }
        let mut seen = vec![false; n];
        let mut stack = succ[d].clone();
        while let Some(b) = stack.pop() {
            if seen[b] || pdom[d][b / 64] >> (b % 64) & 1 == 1 {
                continue;
            }
            seen[b] = true;
            stack.extend(succ[b].iter().copied());
        }
        for b in (0..n).filter(|&b| seen[b]) {
            whole[b] = false;
        }
    }
    Some(whole)
}

pub(super) fn scalar_escapes(p: &Program, st: &Structured) -> Option<Vec<(usize, usize)>> {
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let scalar = |r: Reg, v: Value| match r {
        Reg::S(c) => c != EXEC && c != EXEC + 1 && !is_mask(v),
        Reg::Scc => !st.scc_some.contains_key(&v),
        _ => false,
    };
    let mut def: HashMap<Value, usize> = HashMap::new();
    for (b, block) in p.blocks.iter().enumerate() {
        for phi in &block.phis {
            if scalar(phi.reg, phi.value) {
                def.insert(phi.value, b);
            }
        }
        for inst in &block.insts {
            for &(r, w) in &inst.writes {
                if scalar(r, w) {
                    def.insert(w, b);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (_, region) in lane_regions(st)? {
        let inside = |b: usize| region.get(b).copied().unwrap_or(false);
        for (b, block) in p.blocks.iter().enumerate() {
            if inside(b) {
                continue;
            }
            for phi in &block.phis {
                for &q in &block.preds {
                    if inside(q) && scalar(phi.reg, phi.value) {
                        out.push((p.blocks[q].offset, p.blocks[b].offset));
                    }
                }
            }
            for inst in &block.insts {
                for &(_, v) in &inst.reads {
                    if let Some(&d) = def.get(&v)
                        && inside(d)
                    {
                        out.push((p.blocks[d].offset, p.blocks[b].offset));
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

#[derive(Debug, Default, Clone)]
pub(super) struct LaneVarying {
    pub values: HashSet<Value>,
    pub seeds: [u32; 4],
    pub sites: Vec<(usize, Value, u8)>,
    pub branches: Vec<usize>,
    pub join_branches: Vec<usize>,
    pub loop_branches: Vec<usize>,
}

impl LaneVarying {
    pub(super) fn wanted(&self, mode: u8) -> Vec<usize> {
        match mode {
            0 => Vec::new(),
            2 => self.loop_branches.clone(),
            3 => self.join_branches.clone(),
            _ => self.branches.clone(),
        }
    }
}

pub(super) fn lane_varying(p: &Program, st: &Structured, falls: &crate::resource::Waterfall) -> LaneVarying {
    let waterfall = &falls.reads[..];
    let waterfall_loops: Vec<usize> = falls.compares.iter().map(|s| s.0).collect();
    let n = p.blocks.len();
    let mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v) || st.scc_some.contains_key(&v);
    let scalar = |r: Reg| match r {
        Reg::S(c) => c != EXEC && c != EXEC + 1,
        Reg::Scc => true,
        Reg::V(_) => false,
    };
    let mut read: HashSet<Value> = p.blocks.iter().flat_map(|b| b.insts.iter().flat_map(|i| i.reads.iter().map(|r| r.1))).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for blk in &p.blocks {
            for phi in &blk.phis {
                if read.contains(&phi.value) {
                    for &a in &phi.args {
                        changed |= read.insert(a);
                    }
                }
            }
        }
    }
    let mut out = LaneVarying::default();
    let seed = |out: &mut LaneVarying, b: usize, v: Value, kind: u8| -> bool {
        if mask(v) || !read.contains(&v) {
            return false;
        }
        if out.values.insert(v) {
            out.seeds[usize::from(kind)] += 1;
            out.sites.push((b, v, kind));
        }
        true
    };
    let mut bools: Option<crate::structure::Bools> = None;
    let def: HashMap<Value, &Inst> =
        p.blocks.iter().flat_map(|b| b.insts.iter()).flat_map(|i| i.writes.iter().map(move |w| (w.1, i))).collect();
    let same_in_every_lane = |a: &Atom| match *a {
        Atom::Uniform(_) => true,
        Atom::Lane(v) => def.get(&v).is_some_and(|i| {
            i.reads.iter().all(|r| match r.0 {
                Reg::V(_) => false,
                Reg::S(c) => c == EXEC || c == EXEC + 1 || !waterfall.contains(&r.1),
                Reg::Scc => true,
            })
        }),
        _ => false,
    };
    for (b, region) in lane_regions(st).unwrap_or_default() {
        let LaneExit::Branch { when, .. } = st.exits[b] else { continue };
        let mut found: Vec<(usize, Value, u8)> = Vec::new();
        for j in (0..n).filter(|&j| !region[j] && j != b) {
            let blk = &p.blocks[j];
            if !blk.preds.iter().any(|&q| region[q] || q == b) {
                continue;
            }
            for phi in blk.phis.iter().filter(|q| scalar(q.reg)) {
                let arm: Vec<Value> = blk.preds.iter().zip(&phi.args).filter(|(q, _)| region[**q]).map(|(_, a)| *a).collect();
                let other: Vec<Value> = blk.preds.iter().zip(&phi.args).filter(|(q, _)| !region[**q]).map(|(_, a)| *a).collect();
                if arm.iter().any(|a| other.iter().any(|o| o != a)) {
                    found.push((j, phi.value, 0));
                }
            }
        }
        let mut back = vec![false; n];
        back[b] = true;
        let mut grew = true;
        while grew {
            grew = false;
            for x in 0..n {
                if region[x] && !back[x] && p.blocks[x].exit.successors().iter().any(|&t| back[t]) {
                    back[x] = true;
                    grew = true;
                }
            }
        }
        if p.blocks[b].exit.successors().iter().any(|&t| back[t]) {
            let in_loop = |x: usize| back[x] && (region[x] || x == b);
            let kind = if waterfall_loops.contains(&b) { 3 } else { 1 };
            let mut written: HashSet<Value> = HashSet::new();
            for x in (0..n).filter(|&x| in_loop(x)) {
                for i in &p.blocks[x].insts {
                    written.extend(i.writes.iter().filter(|w| scalar(w.0)).map(|w| w.1));
                }
                written.extend(p.blocks[x].phis.iter().filter(|q| scalar(q.reg)).map(|q| q.value));
            }
            for (x, blk) in p.blocks.iter().enumerate().filter(|(x, _)| !in_loop(*x)) {
                for i in &blk.insts {
                    for r in i.reads.iter().filter(|r| scalar(r.0) && written.contains(&r.1)) {
                        found.push((x, r.1, kind));
                    }
                }
                for phi in &blk.phis {
                    for (q, a) in blk.preds.iter().zip(&phi.args) {
                        if in_loop(*q) && written.contains(a) {
                            found.push((x, *a, kind));
                        }
                    }
                }
            }
        }
        if !found.iter().any(|&(_, v, _)| !mask(v) && read.contains(&v)) {
            continue;
        }
        let bools = bools.get_or_insert_with(|| st.bools.clone());
        let here = bools.decided(when, st.reach[b]);
        if bools.support(here).iter().all(same_in_every_lane) {
            continue;
        }
        for (x, v, kind) in found {
            if seed(&mut out, x, v, kind) && kind < 3 {
                let list = if kind == 0 { &mut out.join_branches } else { &mut out.loop_branches };
                if !list.contains(&b) {
                    list.push(b);
                }
            }
        }
    }
    out.branches = out.join_branches.iter().chain(&out.loop_branches).copied().collect();
    out.branches.sort_unstable();
    out.branches.dedup();
    for &w in waterfall {
        let _ = seed(&mut out, usize::MAX, w, 2);
    }
    let mut changed = true;
    while changed {
        changed = false;
        for blk in &p.blocks {
            for phi in blk.phis.iter().filter(|q| scalar(q.reg) && !mask(q.value)) {
                if !out.values.contains(&phi.value) && phi.args.iter().any(|a| out.values.contains(a)) {
                    out.values.insert(phi.value);
                    changed = true;
                }
            }
            for i in &blk.insts {
                if i.reads.iter().any(|r| scalar(r.0) && out.values.contains(&r.1)) {
                    for w in i.writes.iter().filter(|w| scalar(w.0) && !mask(w.1)) {
                        changed |= out.values.insert(w.1);
                    }
                }
            }
        }
    }
    out
}

pub(super) fn branches_around(st: &Structured, needs: &[usize]) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let tests = if needs.is_empty() { Vec::new() } else { own_loop_tests(st)? };
    for (d, region) in lane_regions(st)? {
        let round = tests.get(d).copied().unwrap_or(false) && needs.contains(&d);
        if round || needs.iter().any(|&b| region.get(b).copied().unwrap_or(false)) {
            st.wave_any.get(d).copied().flatten()?;
            out.push(d);
        }
    }
    Some(out)
}

pub(super) fn branches_around_of(
    p: &Program,
    st: &Structured,
    res: &crate::resource::Resources,
    needs: &[usize],
) -> Option<Vec<usize>> {
    if super::by_hash::current_lowering().alike {
        return super::alike::find(p, st, &res.waterfall.reads)?.branches_around(st, needs);
    }
    branches_around(st, needs)
}

pub(super) const EXEC_TRAP: Why = "a loop lanes outside EXEC cannot leave";

pub(super) fn exec_clear_loops(p: &Program, st: &Structured, spared: &[usize]) -> Vec<usize> {
    if !exec_traps_on() {
        return Vec::new();
    }
    let n = p.blocks.len();
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut rpo = vec![usize::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        rpo[b] = i;
    }
    let mut loops: Vec<(usize, Vec<bool>)> = Vec::new();
    for &latch in &order {
        for head in p.blocks[latch].exit.successors() {
            if rpo[head] > rpo[latch] {
                continue;
            }
            let k = match loops.iter().position(|l| l.0 == head) {
                Some(k) => k,
                None => {
                    let mut body = vec![false; n];
                    body[head] = true;
                    loops.push((head, body));
                    loops.len() - 1
                }
            };
            let body = &mut loops[k].1;
            let mut stack = vec![latch];
            while let Some(b) = stack.pop() {
                if body[b] || rpo[b] == usize::MAX {
                    continue;
                }
                body[b] = true;
                stack.extend(p.blocks[b].preds.iter().copied());
            }
        }
    }
    if loops.is_empty() {
        return Vec::new();
    }
    let mask = |v: Value| st.masks.get(&v).copied();
    let exec_at = |mut b: usize| -> Option<Bool> {
        let at = |i: &Inst, r: Reg| i.write(r).or_else(|| i.read(r));
        for _ in 0..n {
            if let Some(inst) = p.blocks[b].insts.iter().rev().find(|i| at(i, Reg::S(EXEC)).is_some()) {
                let lo = at(inst, Reg::S(EXEC))?;
                let hi = if p.wave64 { Some(at(inst, Reg::S(EXEC + 1))?) } else { None };
                return st.mask_bits(lo, hi);
            }
            if let Some(phi) = p.blocks[b].phis.iter().find(|f| f.reg == Reg::S(EXEC)) {
                return mask(phi.value);
            }
            let [q] = p.blocks[b].preds[..] else { return None };
            b = q;
        }
        None
    };
    let edge = |q: usize, t: usize| match st.exits[q] {
        LaneExit::Branch { when, taken, not_taken } if taken != not_taken && !st.wide.contains(&q) => {
            Some((when, taken == t))
        }
        _ => None,
    };
    let lefts = if spared.is_empty() { Vec::new() } else { crate::ir::left(p) };
    let mut seen = crate::structure::Meets::default();
    let meet = |all: &[(Bool, bool)], seen: &mut crate::structure::Meets| st.bools.meet_seen(all, seen);
    let mut out = Vec::new();
    for (head, body) in &loops {
        let head = *head;
        let joins: Vec<(usize, usize, Bool)> = (0..n)
            .filter(|&y| body[y])
            .flat_map(|y| {
                p.blocks[y].phis.iter().enumerate().filter_map(move |(i, f)| {
                    let m = mask(f.value)?;
                    matches!(st.bools.node(m), Some((Atom::Phi(_), Bool::FALSE, Bool::TRUE))).then_some((y, i, m))
                })
            })
            .collect();
        for q0 in p.blocks[head].preds.iter().copied().filter(|&q| !body[q] && rpo[q] != usize::MAX) {
            let Some(entry) = exec_at(q0) else { continue };
            let mut lane = vec![(entry, false)];
            for site in lefts.iter().filter(|l| spared.contains(&l.block) && l.region[head]) {
                if let Some(&gone) = st.left.get(&site.block) {
                    lane.push((gone, false));
                }
            }
            let mut came = lane.clone();
            came.push((st.reach[q0], true));
            came.extend(edge(q0, head));
            if !meet(&came, &mut seen) {
                continue;
            }
            let mut held: Vec<usize> = (0..joins.len()).collect();
            loop {
                let assumed: Vec<(Bool, bool)> = held.iter().map(|&j| (joins[j].2, false)).collect();
                let before = held.len();
                held.retain(|&j| {
                    let (y, i, _) = joins[j];
                    let phi = &p.blocks[y].phis[i];
                    p.blocks[y].preds.iter().enumerate().all(|(k, &q)| {
                        if rpo[q] == usize::MAX || (!body[q] && q != q0) {
                            return true;
                        }
                        let Some(m) = phi.args.get(k).and_then(|&a| mask(a)) else { return false };
                        let mut c = lane.clone();
                        c.push((st.reach[q], true));
                        c.extend(edge(q, y));
                        if body[q] {
                            c.extend(assumed.iter().copied());
                        }
                        c.push((m, true));
                        !meet(&c, &mut seen)
                    })
                });
                if held.len() == before {
                    break;
                }
            }
            lane.extend(held.iter().map(|&j| (joins[j].2, false)));
            let (mut leaves, mut kept) = (false, Vec::new());
            for x in (0..n).filter(|&x| body[x]) {
                let mut at = lane.clone();
                at.push((st.reach[x], true));
                match st.exits[x] {
                    LaneExit::Jump(t) if !body[t] => leaves |= meet(&at, &mut seen),
                    LaneExit::End | LaneExit::Indirect => leaves |= meet(&at, &mut seen),
                    LaneExit::Branch { when, taken, not_taken } if !(body[taken] && body[not_taken]) => {
                        if !meet(&at, &mut seen) {
                            continue;
                        }
                        at.push((when, !body[taken]));
                        if st.wide.contains(&x) || meet(&at, &mut seen) {
                            leaves = true;
                        } else {
                            kept.push(x);
                        }
                    }
                    _ => {}
                }
            }
            if !leaves {
                for x in kept {
                    if !out.contains(&x) {
                        out.push(x);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out
}

thread_local! {
    #[cfg(test)]
    static EXEC_TRAPS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn exec_traps_on() -> bool {
    #[cfg(test)]
    if EXEC_TRAPS_OFF.get() {
        return false;
    }
    true
}

#[cfg(test)]
pub(super) fn without_exec_traps<R>(f: impl FnOnce() -> R) -> R {
    let was = EXEC_TRAPS_OFF.replace(true);
    let r = f();
    EXEC_TRAPS_OFF.set(was);
    r
}

pub(super) fn needs_every_lane(what: &str) -> bool {
    what.ends_with("where not every lane runs") || what == MASK_ELSEWHERE
}

pub(super) fn take_needs() -> Vec<usize> {
    NEEDS.take()
}

pub(super) fn set_needs(needs: Vec<usize>) {
    NEEDS.set(needs);
}

thread_local! {
    static LIVE_QUADS: std::cell::Cell<[u32; 2]> = const { std::cell::Cell::new([0; 2]) };
}

pub(super) fn take_live_quads() -> [u32; 2] {
    LIVE_QUADS.take()
}

fn need(block: usize) {
    NEEDS.with_borrow_mut(|n| {
        if !n.contains(&block) {
            n.push(block);
        }
    });
}

thread_local! {
    static HAZARDS: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub(super) const LOOP_MEET: u8 = 1;
pub(super) const FIRST_OWN: u8 = 2;

pub(super) fn hazards() -> u8 {
    HAZARDS.get()
}

thread_local! {
    static ROUNDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn rounds_refused() -> bool {
    ROUNDS.get()
}

pub(super) fn forget_rounds() {
    ROUNDS.set(false);
}

fn rounds_off() -> bool {
    #[cfg(test)]
    if TEST_ROUNDS_OFF.get() {
        return true;
    }
    false
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ROUNDS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn lane_uniform(p: &Program, st: &Structured, all: &[bool]) -> HashSet<Value> {
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let mut same: HashSet<Value> = HashSet::new();
    for b in crate::ir::reverse_postorder(&p.blocks) {
        let block = &p.blocks[b];
        let whole = block.preds.iter().all(|&q| all.get(q).copied().unwrap_or(false));
        for phi in &block.phis {
            if matches!(phi.reg, Reg::V(_)) && whole && phi.args.iter().all(|a| same.contains(a)) {
                same.insert(phi.value);
            }
        }
        for (i, inst) in block.insts.iter().enumerate() {
            let name = inst.name();
            let ops: Vec<Operand> = match &inst.fields {
                Fields::Valu(v)
                    if v.dpp.is_none()
                        && v.sdwa.is_none()
                        && !name.starts_with("v_mbcnt")
                        && !name.starts_with("v_cmpx")
                        && !name.contains("lane") =>
                {
                    v.src.clone()
                }
                _ => continue,
            };
            if st.guards[b][i].is_some() {
                continue;
            }
            let alike = ops.iter().all(|op| match *op {
                Operand::Vector { reg, .. } => {
                    let read: Vec<Value> =
                        inst.reads.iter().filter(|r| matches!(r.0, Reg::V(x) if x >= reg)).map(|r| r.1).collect();
                    !read.is_empty() && read.iter().all(|x| same.contains(x))
                }
                Operand::Scalar { code, .. } if code != NULL => {
                    inst.read(Reg::S(code)).is_none_or(|x| !is_mask(x) || same.contains(&x))
                }
                _ => true,
            });
            if alike {
                same.extend(inst.writes.iter().filter(|w| w.0 != Reg::Scc).map(|w| w.1));
            }
        }
    }
    same
}

#[derive(Default)]
struct Made {
    makes: HashSet<Value>,
    evals: HashSet<(usize, usize)>,
    reads: HashSet<(usize, usize)>,
}

fn scalar_made(p: &Program, st: &Structured, all: &[bool], per_lane: &[Value]) -> Made {
    const PLAIN: &[&str] = &[
        "v_mov_b32", "v_add_f32", "v_sub_f32", "v_subrev_f32", "v_mul_f32", "v_mul_legacy_f32",
        "v_rcp_f32", "v_rcp_iflag_f32", "v_rsq_f32", "v_sqrt_f32", "v_max_f32", "v_min_f32",
        "v_fma_f32", "v_mad_f32", "v_mad_legacy_f32", "v_cvt_f32_u32", "v_cvt_f32_i32",
        "v_cvt_u32_f32", "v_cvt_i32_f32", "v_add_nc_u32", "v_sub_nc_u32", "v_subrev_nc_u32",
        "v_mul_lo_u32", "v_mul_hi_u32", "v_lshlrev_b32", "v_lshrrev_b32", "v_ashrrev_i32",
        "v_and_b32", "v_or_b32", "v_xor_b32", "v_not_b32", "v_lshl_add_u32", "v_add3_u32",
        "v_min_u32", "v_max_u32", "v_floor_f32", "v_trunc_f32", "v_rndne_f32", "v_ceil_f32",
        "v_cvt_f32_f16", "v_cvt_f32_ubyte0", "v_cvt_f32_ubyte1", "v_cvt_f32_ubyte2",
        "v_cvt_f32_ubyte3", "v_fma_mix_f32",
    ];
    let n = p.blocks.len();
    let is_mask = |v: Value| st.masks.contains_key(&v) || st.highs.contains_key(&v);
    let scalar = |r: Reg| matches!(r, Reg::Scc) || matches!(r, Reg::S(c) if c != EXEC && c != EXEC + 1);
    let mut tainted: HashSet<Value> = per_lane.iter().copied().collect();
    let mut def: HashMap<Value, usize> = HashMap::new();
    for (b, block) in p.blocks.iter().enumerate() {
        def.extend(block.phis.iter().map(|phi| (phi.value, b)));
        def.extend(block.insts.iter().flat_map(|i| i.writes.iter().map(move |w| (w.1, b))));
    }
    let mut changed = !tainted.is_empty();
    while changed {
        changed = false;
        for block in &p.blocks {
            for phi in &block.phis {
                if scalar(phi.reg) && phi.args.iter().any(|a| tainted.contains(a)) {
                    changed |= tainted.insert(phi.value);
                }
            }
            for inst in &block.insts {
                if inst.reads.iter().any(|r| scalar(r.0) && tainted.contains(&r.1)) {
                    for w in inst.writes.iter().filter(|w| scalar(w.0)) {
                        changed |= tainted.insert(w.1);
                    }
                }
            }
        }
    }
    let onward = |from: usize, walls: &[(usize, usize)]| -> Vec<bool> {
        let mut seen = vec![false; n];
        let mut stack = p.blocks[from].exit.successors();
        while let Some(x) = stack.pop() {
            if !std::mem::replace(&mut seen[x], true) && !walls.iter().any(|w| w.0 == x) {
                stack.extend(p.blocks[x].exit.successors());
            }
        }
        seen
    };
    let bools = std::cell::RefCell::new(st.bools.clone());
    let covers = |sites: &[(usize, usize)], at: (usize, usize)| -> bool {
        let here = st.guards[at.0][at.1];
        sites.iter().all(|&(b, i)| {
            let there = st.guards[b][i];
            let Some(g) = there else {
                return true;
            };
            if there != here
                && !here.is_some_and(|h| bools.borrow_mut().implies(h, g))
                && !bools.borrow_mut().implies(st.reach[at.0], g)
            {
                return false;
            }
            if b == at.0 && i < at.1 {
                return true;
            }
            let after = onward(b, sites);
            st.bools.support(g).iter().all(|a| {
                a.values().all(|v| {
                    def.get(&v).is_none_or(|&d| {
                        !after[d] || !(d == at.0 || !sites.iter().any(|w| w.0 == d) && onward(d, sites)[at.0])
                    })
                })
            })
        })
    };
    let sections: Vec<_> = (0..n).map(|b| super::wave::sections(p, b)).collect();
    let mut sites: HashMap<Value, Vec<(usize, usize)>> = HashMap::new();
    let mut out = Made::default();
    let order = crate::ir::reverse_postorder(&p.blocks);
    let mut changed = true;
    while changed {
        changed = false;
        for &b in &order {
            let block = &p.blocks[b];
            for phi in &block.phis {
                if !matches!(phi.reg, Reg::V(_))
                    || sites.contains_key(&phi.value)
                    || !block.preds.iter().all(|&q| all.get(q).copied().unwrap_or(false))
                    || !phi.args.iter().all(|a| sites.contains_key(a))
                {
                    continue;
                }
                let mut from: Vec<(usize, usize)> = phi.args.iter().flat_map(|a| sites[a].clone()).collect();
                from.sort_unstable();
                from.dedup();
                sites.insert(phi.value, from);
                out.makes.insert(phi.value);
                changed = true;
            }
            for (i, inst) in block.insts.iter().enumerate() {
                let name = inst.name();
                if sections[b].iter().any(|(s, sec)| i > *s && i < sec.end) {
                    continue;
                }
                let made_at = |reg: u8, sites: &HashMap<Value, Vec<(usize, usize)>>, covers: &dyn Fn(&[(usize, usize)], (usize, usize)) -> bool| {
                    inst.read(Reg::V(reg)).is_some_and(|y| sites.get(&y).is_some_and(|s| covers(s, (b, i))))
                };
                if name == "v_readfirstlane_b32" {
                    if let Fields::Valu(v) = &inst.fields
                        && let Some(&Operand::Vector { reg, .. }) = v.src.first()
                        && made_at(reg, &sites, &covers)
                    {
                        changed |= out.reads.insert((b, i));
                    }
                    continue;
                }
                if out.evals.contains(&(b, i)) {
                    continue;
                }
                if inst.reads.iter().any(|&(r, x)| scalar(r) && (tainted.contains(&x) || is_mask(x)))
                    || inst.writes.iter().any(|w| !matches!(w.0, Reg::V(_)))
                    || inst.writes.is_empty()
                {
                    continue;
                }
                let ok = match &inst.fields {
                    Fields::Valu(v) => {
                        PLAIN.contains(&name)
                            && v.dpp.is_none()
                            && v.sdwa.is_none()
                            && inst.writes.len() == 1
                            && matches!(v.dst, Some(Operand::Vector { dwords: 1, .. }))
                            && v.src.iter().all(|op| match *op {
                                Operand::Vector { reg, dwords } => dwords == 1 && made_at(reg, &sites, &covers),
                                Operand::Scalar { .. } | Operand::Const(_) | Operand::Literal(_) => true,
                                _ => false,
                            })
                    }
                    Fields::Buffer { addr, soffset, offen, idxen, lds, tfe, .. } => {
                        name.starts_with("buffer_load_")
                            && !lds
                            && !tfe
                            && matches!(soffset, Operand::Scalar { .. } | Operand::Const(_))
                            && match *addr {
                                Operand::Vector { reg, dwords } if *offen || *idxen => {
                                    (0..dwords).all(|k| made_at(reg + k, &sites, &covers))
                                }
                                _ => true,
                            }
                    }
                    Fields::Image { addr, .. } => {
                        matches!(name, "image_load" | "image_load_mip")
                            && addr.iter().all(|op| match *op {
                                Operand::Vector { reg, dwords } => (0..dwords).all(|k| made_at(reg + k, &sites, &covers)),
                                _ => false,
                            })
                    }
                    _ => false,
                };
                if ok {
                    for w in &inst.writes {
                        sites.insert(w.1, vec![(b, i)]);
                        out.makes.insert(w.1);
                    }
                    out.evals.insert((b, i));
                    changed = true;
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wave {
    Plain,
    First,
    Total(super::wave::Op),
    Prefix,
    Base,
    Mixed,
}

const MEETING_MODE: u32 = 1 | 8;

pub(super) const BARRIER_APART: Why = "a group barrier where not every lane runs";

fn lds_meetings(
    p: &crate::ir::Program,
    st: &Structured,
    all: &[bool],
    lane: Option<Value>,
) -> Result<Vec<Meetings>, Option<&'static str>> {
    let n = st.exits.len();
    let succ = |b: usize| -> Vec<usize> {
        match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch { taken, not_taken, .. } => vec![taken, not_taken],
            LaneExit::End | LaneExit::Indirect => Vec::new(),
        }
    };
    let mut region: Vec<usize> = (0..n).collect();
    fn find(region: &mut [usize], mut b: usize) -> usize {
        while region[b] != b {
            region[b] = region[region[b]];
            b = region[b];
        }
        b
    }
    for b in 0..n {
        for t in succ(b) {
            if !all[b] && !all[t] {
                let (x, y) = (find(&mut region, b), find(&mut region, t));
                region[x] = y;
            }
        }
    }
    let mut reads = vec![false; n];
    let mut writes = vec![false; n];
    let mut written: Vec<Vec<(usize, Option<&'static str>)>> = vec![Vec::new(); n];
    for (b, block) in p.blocks.iter().enumerate().take(n) {
        if all[b] {
            continue;
        }
        let r = find(&mut region, b);
        for i in &block.insts {
            match lds_use(i) {
                LdsUse::Read => reads[r] = true,
                LdsUse::Write => {
                    writes[r] = true;
                    written[r].push((b, commuting_write(i)));
                }
                LdsUse::Barrier | LdsUse::None => {}
            }
        }
    }
    let lockstep = lds_lockstep();
    let halves = lane.map(|v| half_atoms(p, v));
    let mut memo: HashMap<(Bool, Atom), bool> = HashMap::new();
    for r in (0..n).filter(|&r| reads[r] && writes[r]) {
        let blocks: Vec<usize> = (0..n).filter(|&b| !all[b] && find(&mut region, b) == r).collect();
        let one_half = match (&blocks[..], &halves) {
            (&[b], Some((lower, upper))) => {
                let skipped = match (&p.blocks[b].preds[..], st.exits[b]) {
                    (&[d], LaneExit::Jump(j)) => all[d] && all[j] && succ(d).contains(&j),
                    _ => false,
                };
                let only = |atoms: &[Atom], memo: &mut HashMap<(Bool, Atom), bool>| {
                    atoms.iter().any(|&a| holds_only_with(st, st.reach[b], a, memo))
                };
                skipped && (only(lower, &mut memo) || only(upper, &mut memo))
            }
            _ => false,
        };
        match (one_half, lockstep) {
            (true, true) => {}
            (true, false) => return Err(Some("TILES-LDS-HALF")),
            (false, _) => return Err(None),
        }
    }
    if !lockstep {
        let unordered = |w: &[(usize, Option<&'static str>)], inside: &dyn Fn(usize) -> bool| {
            let commute = w.iter().all(|&(_, op)| op.is_some() && op == w[0].1);
            commute || w.len() <= 1 && w.iter().all(|&(b, _)| !on_a_cycle(b, &succ, inside))
        };
        let roots: Vec<usize> = (0..n).filter(|&b| !all[b] && find(&mut region, b) == b).collect();
        for &r in &roots {
            let blocks: Vec<bool> = (0..n).map(|b| !all[b] && find(&mut region, b) == r).collect();
            if !unordered(&written[r], &|b| blocks[b]) {
                return Err(Some("TILES-LDS-WRITES"));
            }
        }
        let mut arm: Vec<usize> = (0..n).collect();
        for a in (0..n).filter(|&a| all[a]) {
            let next: Vec<usize> = succ(a).into_iter().filter(|&t| !all[t]).collect();
            let before: Vec<usize> = (0..n).filter(|&x| !all[x] && succ(x).contains(&a)).collect();
            for side in [next, before] {
                let heads: Vec<usize> = side.into_iter().map(|b| find(&mut region, b)).collect();
                for w in heads.windows(2) {
                    let (x, y) = (find(&mut arm, w[0]), find(&mut arm, w[1]));
                    arm[x] = y;
                }
            }
        }
        let arms: Vec<usize> = roots.iter().map(|&r| find(&mut arm, r)).collect();
        for (k, &s) in arms.iter().enumerate() {
            if arms[..k].contains(&s) {
                continue;
            }
            let members: Vec<usize> = roots.iter().zip(&arms).filter(|&(_, &a)| a == s).map(|(&r, _)| r).collect();
            if members.len() < 2 {
                continue;
            }
            let read = members.iter().any(|&r| reads[r]);
            let w: Vec<(usize, Option<&'static str>)> = members.iter().flat_map(|&r| written[r].iter().copied()).collect();
            let blocks: Vec<bool> = (0..n).map(|b| !all[b] && members.contains(&find(&mut region, b))).collect();
            if read && !w.is_empty() || !unordered(&w, &|b| blocks[b]) {
                return Err(Some("TILES-LDS-ARMS"));
            }
        }
    }
    let mut meet = vec![Meetings::default(); n];
    for b in 0..n {
        for t in succ(b) {
            if all[b] && !all[t] {
                let r = find(&mut region, t);
                meet[b].exit |= reads[r] || writes[r];
                meet[b].exit_writes |= writes[r];
            } else if !all[b] && all[t] {
                let r = find(&mut region, b);
                meet[t].start |= reads[r] || writes[r];
            }
        }
    }
    Ok(meet)
}

fn commuting_write(inst: &Inst) -> Option<&'static str> {
    match inst.name() {
        "ds_add_u32" | "ds_sub_u32" => Some("add"),
        "ds_or_b32" => Some("or"),
        "ds_and_b32" => Some("and"),
        "ds_xor_b32" => Some("xor"),
        "ds_min_u32" => Some("min_u32"),
        "ds_max_u32" => Some("max_u32"),
        "ds_min_i32" => Some("min_i32"),
        "ds_max_i32" => Some("max_i32"),
        "ds_min_f32" => Some("min_f32"),
        "ds_max_f32" => Some("max_f32"),
        _ => None,
    }
}

fn on_a_cycle(b: usize, succ: &dyn Fn(usize) -> Vec<usize>, inside: &dyn Fn(usize) -> bool) -> bool {
    let mut seen = HashSet::new();
    let mut stack = succ(b);
    while let Some(x) = stack.pop() {
        if x == b {
            return true;
        }
        if inside(x) && seen.insert(x) {
            stack.extend(succ(x));
        }
    }
    false
}

fn lds_lockstep() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_LOCKSTEP.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LDS_LOCKSTEP").is_some_and(|v| v.to_str().map(str::trim) == Some("1")))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_LDS_LOCKSTEP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn lds_bounds() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_BOUNDS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LDS_BOUNDS").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_LDS_BOUNDS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_IDLE_LDS_READS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn idle_lds_reads_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_IDLE_LDS_READS.get() {
        return on;
    }
    IDLE_LDS_READS.get()
}

#[derive(Clone, Copy, Default)]
struct Meetings {
    start: bool,
    exit: bool,
    exit_writes: bool,
}

#[derive(Default)]
struct LdsLeft {
    reads: HashSet<(usize, usize)>,
    start: Vec<bool>,
    exit: Vec<bool>,
}

#[derive(PartialEq)]
enum LdsUse {
    Read,
    Write,
    Barrier,
    None,
}

fn lds_use(inst: &Inst) -> LdsUse {
    let name = inst.name();
    match &inst.fields {
        Fields::Ds { .. } if name.starts_with("ds_swizzle") || name.contains("permute") => LdsUse::None,
        Fields::Ds { .. } if name.starts_with("ds_read") => LdsUse::Read,
        Fields::Ds { .. } => LdsUse::Write,
        Fields::Buffer { lds: true, .. } | Fields::Flat { lds: true, .. } => LdsUse::Write,
        Fields::Sopp { .. } if name == "s_barrier" => LdsUse::Barrier,
        _ => LdsUse::None,
    }
}

fn lds_left_out(p: &Program, st: &Structured, all: &[bool], meet: Option<&[Meetings]>) -> LdsLeft {
    let n = p.blocks.len().min(st.exits.len()).min(all.len());
    let none = Meetings::default();
    let meet_at = |b: usize| meet.map_or(none, |m| m.get(b).copied().unwrap_or(none));
    let own = |b: usize| meet.is_none() || all[b];
    let inside: Vec<HashSet<usize>> = (0..n)
        .map(|b| {
            super::wave::sections(p, b).iter().flat_map(|(&start, sec)| start + 1..sec.end).collect()
        })
        .collect();
    let succ = |b: usize| -> Vec<usize> {
        match st.exits[b] {
            LaneExit::Jump(t) => vec![t],
            LaneExit::Branch { taken, not_taken, .. } => vec![taken, not_taken],
            LaneExit::End | LaneExit::Indirect => Vec::new(),
        }
    };
    let walk = |b: usize, mut dirty: bool, mut left: Option<&mut LdsLeft>| -> bool {
        let m = meet_at(b);
        if m.start {
            if !dirty && let Some(l) = left.as_deref_mut() {
                l.start[b] = true;
            }
            dirty = false;
        }
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            let lowered = !inside[b].contains(&i);
            match lds_use(inst) {
                LdsUse::Write => dirty = true,
                LdsUse::Read if lowered && own(b) => {
                    if !dirty && let Some(l) = left.as_deref_mut() {
                        l.reads.insert((b, i));
                    }
                    dirty = false;
                }
                LdsUse::Barrier if lowered && all[b] => dirty = false,
                _ => {}
            }
        }
        if m.exit {
            if !dirty && !m.exit_writes && let Some(l) = left.as_deref_mut() {
                l.exit[b] = true;
            }
            dirty = false;
        }
        dirty
    };
    let mut dirty_in = vec![false; n];
    loop {
        let mut changed = false;
        for b in 0..n {
            if !walk(b, dirty_in[b], None) {
                continue;
            }
            for t in succ(b) {
                if t < n && !dirty_in[t] {
                    dirty_in[t] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut left = LdsLeft { reads: HashSet::new(), start: vec![false; n], exit: vec![false; n] };
    for b in 0..n {
        walk(b, dirty_in[b], Some(&mut left));
    }
    left
}

fn half_lane(p: &Program, native: &crate::native::NativeProgram) -> Option<Value> {
    let StageIo::Cs(cs) = &native.io else { return None };
    if !super::by_hash::current_lowering().halves || !native.wave64 || cs.threads != [64, 1, 1] {
        return None;
    }
    p.inputs.iter().find(|i| i.0 == Reg::V(0)).map(|i| i.1)
}

fn half_atoms(p: &Program, lane: Value) -> (Vec<Atom>, Vec<Atom>) {
    let (mut lower, mut upper) = (Vec::new(), Vec::new());
    for inst in p.blocks.iter().flat_map(|b| &b.insts) {
        let Fields::Valu(v) = &inst.fields else { continue };
        let name = inst.name();
        let Some(rest) = name.strip_prefix("v_cmpx_").or_else(|| name.strip_prefix("v_cmp_")) else { continue };
        let Some(test) = rest.strip_suffix("_u32").or_else(|| rest.strip_suffix("_i32")) else { continue };
        if v.dpp.is_some() || v.sdwa.is_some() {
            continue;
        }
        let k = |o: &Operand| match *o {
            Operand::Const(c) => crate::resource::inline(c).filter(|&k| k < 64),
            Operand::Literal(x) if x < 64 => Some(x),
            _ => None,
        };
        let is_lane = |o: &Operand| matches!(*o, Operand::Vector { reg, .. } if inst.read(Reg::V(reg)) == Some(lane));
        let (test, k) = match &v.src[..] {
            [a, b] if is_lane(b) => match (k(a), test) {
                (Some(k), "gt") => ("lt", k),
                (Some(k), "lt") => ("gt", k),
                (Some(k), "ge") => ("le", k),
                (Some(k), "le") => ("ge", k),
                (Some(k), "eq") => ("eq", k),
                _ => continue,
            },
            [a, b] if is_lane(a) => match k(b) {
                Some(k) => (test, k),
                None => continue,
            },
            _ => continue,
        };
        let low = match test {
            "lt" if k <= 32 => true,
            "le" if k <= 31 => true,
            "eq" => k <= 31,
            "gt" if k >= 31 => false,
            "ge" if k >= 32 => false,
            _ => continue,
        };
        let atoms = inst.writes.iter().filter(|w| matches!(w.0, Reg::S(_))).map(|w| Atom::Lane(w.1));
        if low { lower.extend(atoms) } else { upper.extend(atoms) }
    }
    (lower, upper)
}

fn holds_only_with(st: &Structured, b: Bool, a: Atom, memo: &mut HashMap<(Bool, Atom), bool>) -> bool {
    if b == Bool::FALSE {
        return true;
    }
    if let Some(&r) = memo.get(&(b, a)) {
        return r;
    }
    let r = match st.bools.node(b) {
        None => false,
        Some((x, lo, _)) if x == a => lo == Bool::FALSE,
        Some((_, lo, hi)) => holds_only_with(st, lo, a, memo) && holds_only_with(st, hi, a, memo),
    };
    memo.insert((b, a), r);
    r
}

fn lane_constant_masks(st: &Structured) -> bool {
    let whens = st.exits.iter().filter_map(|e| match *e {
        LaneExit::Branch { when, .. } => Some(when),
        _ => None,
    });
    lane_constant_from(st, st.guards.iter().flatten().flatten().copied().chain(whens).collect())
}

fn lane_constant_from(st: &Structured, mut work: Vec<Bool>) -> bool {
    let (mut seen, mut joins) = (HashSet::new(), HashSet::new());
    while let Some(g) = work.pop() {
        if !seen.insert(g) {
            continue;
        }
        for a in st.bools.support(g) {
            match a {
                Atom::Opaque(..) | Atom::Constant(_) => return true,
                Atom::Phi(id) if joins.insert(id) => {
                    if let Some(edges) = st.phi_masks.get(&id) {
                        work.extend(edges.iter().copied());
                    }
                }
                _ => {}
            }
        }
    }
    false
}

fn first_lane_unproven(p: &Program, st: &Structured, res: &Resources) -> bool {
    let reads: Vec<(usize, usize, Value)> = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, blk)| blk.insts.iter().enumerate().map(move |(i, inst)| (b, i, inst)))
        .filter(|(_, _, inst)| inst.name() == "v_readfirstlane_b32")
        .filter(|(_, _, inst)| !inst.writes.first().is_some_and(|w| res.waterfall.reads.contains(&w.1)))
        .filter_map(|(b, i, inst)| match &inst.fields {
            Fields::Valu(v) => match v.src.first() {
                Some(&Operand::Vector { reg, .. }) => inst.read(Reg::V(reg)).map(|x| (b, i, x)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    if reads.is_empty() {
        return false;
    }
    let Some(all) = all_lane_blocks(st) else { return true };
    let uniform = lane_uniform(p, st, &all);
    let own = super::own_bits::find(p, st);
    let mut per_lane = res.waterfall.reads.clone();
    per_lane.extend(own.totals.iter().chain(&own.alike).copied());
    let made = scalar_made(p, st, &all, &per_lane);
    let scalars = super::made::find(p, st, &all);
    reads.iter().any(|&(b, i, x)| {
        !(uniform.contains(&x) || own.alike.contains(&x) || made.reads.contains(&(b, i)) || scalars.reads.contains(&(b, i)))
    })
}

fn select_lane_masks<'i>(st: &Structured, insts: impl Iterator<Item = &'i Inst>) -> bool {
    if !select_mask_lanes() {
        return false;
    }
    let mut work = Vec::new();
    for i in insts {
        let n = i.name();
        let select = n == "v_cndmask_b32";
        if !select && !n.contains("_co_ci_") {
            continue;
        }
        let Fields::Valu(v) = &i.fields else { continue };
        let Some(&Operand::Scalar { code, .. }) = v.src.get(2) else { continue };
        let Some(m) = i.read(Reg::S(code)) else { continue };
        match st.masks.get(&m) {
            Some(&b) => work.push(b),
            None if select => return true,
            None => {}
        }
    }
    lane_constant_from(st, work)
}

fn select_mask_lanes() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SELECT_MASK_LANES.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_SELECT_MASK_LANES").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_SELECT_MASK_LANES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

static HOST_MAX_WAVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_host_max_wave(lanes: u32) {
    HOST_MAX_WAVE.store(lanes, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    static NEEDS: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    static CONSOLE_BRANCHES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LOCAL_WAVES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static IDLE_LDS_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LOCAL_ANY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MADE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static KILLS_GO_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn with_kills_going_on<R>(f: impl FnOnce() -> R) -> R {
    let was = KILLS_GO_ON.replace(true);
    let r = f();
    KILLS_GO_ON.set(was);
    r
}

pub(super) fn with_made<R>(f: impl FnOnce() -> R) -> R {
    let was = MADE.replace(true);
    let r = f();
    MADE.set(was);
    r
}

pub(super) fn made_on() -> bool {
    MADE.get()
}

pub(super) fn with_console_branches<R>(f: impl FnOnce() -> R) -> R {
    let was = CONSOLE_BRANCHES.replace(true);
    let r = f();
    CONSOLE_BRANCHES.set(was);
    r
}

pub(super) fn with_local_waves_any<R>(f: impl FnOnce() -> R) -> R {
    let was = LOCAL_ANY.replace(true);
    let r = with_local_waves(f);
    LOCAL_ANY.set(was);
    r
}

pub(super) fn with_idle_lds_reads<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = IDLE_LDS_READS.replace(on);
    let r = f();
    IDLE_LDS_READS.set(was);
    r
}

pub(super) fn with_local_waves<R>(f: impl FnOnce() -> R) -> R {
    let was = LOCAL_WAVES.replace(true);
    let r = f();
    LOCAL_WAVES.set(was);
    r
}

pub(super) const ONLY_DATA: &str = "a descriptor read only as data";

thread_local! {
    static MEASURED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn with_measured_descriptors<R>(f: impl FnOnce() -> R) -> R {
    let was = MEASURED.replace(true);
    let r = f();
    MEASURED.set(was);
    r
}

thread_local! {
    static LANE_PAIRS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static QUAD_MASK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FP16_EXPORTS: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub fn with_fp16_exports<R>(mask: u8, f: impl FnOnce() -> R) -> R {
    let was = FP16_EXPORTS.replace(mask);
    let r = f();
    FP16_EXPORTS.set(was);
    r
}

pub(super) fn with_quad_mask<R>(f: impl FnOnce() -> R) -> R {
    let was = QUAD_MASK.replace(true);
    let r = f();
    QUAD_MASK.set(was);
    r
}

pub(super) fn with_lane_pairs<R>(f: impl FnOnce() -> R) -> R {
    let was = LANE_PAIRS.replace(true);
    let r = f();
    LANE_PAIRS.set(was);
    r
}

fn group_memory(inst: &Inst) -> bool {
    let name = inst.name();
    matches!(inst.fields, Fields::Ds { .. }) && !(name.starts_with("ds_swizzle") || name.contains("permute"))
}

fn implicit_derivatives(name: &str) -> bool {
    matches!(name, "image_sample" | "image_sample_o" | "image_sample_cl" | "image_sample_b" | "image_sample_b_cl")
}

fn quad_swizzle(offset: u32) -> bool {
    offset & 0x8000 != 0 || offset & 0x1C == 0x1C && offset & 0x380 == 0 && offset >> 10 & 0x1F < 4
}

pub(super) fn lane_reads(p: &Program, stage: HwStage, wave64: bool) -> [usize; 3] {
    let mut n = [0; 3];
    for inst in p.blocks.iter().flat_map(|b| &b.insts) {
        let name = inst.name();
        match (stage, &inst.fields) {
            (HwStage::Ps, Fields::Ds { offset0, offset1, .. }) if name == "ds_swizzle_b32" => {
                n[0] += usize::from(quad_swizzle(u32::from(*offset0) | u32::from(*offset1) << 8));
            }
            (HwStage::Ps, Fields::Valu(v)) => {
                n[0] += usize::from(matches!(v.dpp, Some(Dpp::Row { ctrl: 0..=0xFF, .. })));
            }
            (HwStage::Cs, _) if implicit_derivatives(name) => n[1] += 1,
            (HwStage::Cs, _) if wave64 && name == "ds_bpermute_b32" => n[2] += 1,
            _ => {}
        }
    }
    n
}

thread_local! {
    static HOST_WAVE_ASKED: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

pub fn with_host_wave<R>(lanes: u32, f: impl FnOnce() -> R) -> R {
    let was = HOST_WAVE_ASKED.replace(Some(lanes));
    let r = f();
    HOST_WAVE_ASKED.set(was);
    r
}

pub fn host_uses_wave32() -> bool {
    if LANE_PAIRS.get() {
        return false;
    }
    if let Some(lanes) = HOST_WAVE_ASKED.get() {
        return lanes == 32;
    }
    #[cfg(test)]
    if let Some(lanes) = TEST_HOST_WAVE.get() {
        return lanes == 32;
    }
    HOST_MAX_WAVE.load(std::sync::atomic::Ordering::Relaxed) == 32
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_HOST_WAVE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_ZERO_MASK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_MASK_ROOT_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static TEST_MASK_BITS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static TEST_UNUSED_DESCRIPTORS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn zero_mask_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ZERO_MASK.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_WAVE_ZERO_MASK").is_none_or(|v| v != "0"))
}

fn loop_exit() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LOOP_EXIT.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LOOP_EXIT").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_LOOP_EXIT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn own_size_handle() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_BUFSIZE_HANDLE.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_BUFSIZE_HANDLE").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_BUFSIZE_HANDLE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn zero_stride_null() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ZERO_STRIDE_NULL.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_ZERO_STRIDE_NULL").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

fn null_slot() -> u32 {
    #[cfg(test)]
    if let Some(slot) = TEST_NULL_SLOT.get() {
        return slot;
    }
    match super::shader::view_title_limit() {
        0 => super::shader::view_heap_limit(),
        slot => slot,
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_ZERO_STRIDE_NULL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_NULL_SLOT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

fn mad64_words() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_MAD64_WORDS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_MAD64_WORDS").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_MAD64_WORDS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn mad64_carry<E: narrow16::Ops>(e: &mut E, high: E::V, x_high: E::V) -> E::V {
    e.cmp(pred::IULT, high, x_high)
}

fn firstlane_own() -> bool {
    if FIRST_OWN_NET.get() {
        return true;
    }
    if super::by_hash::current_lowering().exact_first_lane {
        return false;
    }
    #[cfg(test)]
    if let Some(on) = TEST_FIRSTLANE_OWN.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_FIRSTLANE_OWN").map_or(!cfg!(test), |v| v != "0"))
}

thread_local! {
    static FIRST_OWN_NET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FIRST_REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn with_first_lane_own<R>(f: impl FnOnce() -> R) -> R {
    let was = FIRST_OWN_NET.replace(true);
    let r = f();
    FIRST_OWN_NET.set(was);
    r
}

pub(super) fn take_first_refused() -> bool {
    FIRST_REFUSED.take()
}

thread_local! {
    static FIRST_LANE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FIRST_FORCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_FIRSTLANE_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn first_lane_on() -> bool {
    #[cfg(test)]
    if TEST_FIRSTLANE_OFF.get() {
        return false;
    }
    !FIRST_LANE_OFF.get()
}

pub(super) fn without_first_lane<R>(f: impl FnOnce() -> R) -> R {
    let was = FIRST_LANE_OFF.replace(true);
    let r = f();
    FIRST_LANE_OFF.set(was);
    r
}

pub(super) fn take_first_forced() -> bool {
    FIRST_FORCED.take()
}

pub(super) fn noting_first_forced<R>(f: impl FnOnce() -> R) -> (R, bool) {
    let was = FIRST_FORCED.take();
    let r = f();
    let now = FIRST_FORCED.get();
    FIRST_FORCED.set(was || now);
    (r, now)
}

pub(super) const GROUP_MEMORY: Why = "group shared memory past the host's 32 KiB";

thread_local! {
    static GROUP_LIMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn group_limit() -> bool {
    GROUP_LIMIT.get()
}

pub(super) fn with_group_limit<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = GROUP_LIMIT.replace(on);
    let r = f();
    GROUP_LIMIT.set(was);
    r
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_FIRSTLANE_OWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn mask_root_off() -> bool {
    #[cfg(test)]
    if TEST_MASK_ROOT_OFF.get() {
        return true;
    }
    false
}

fn mask_bits_off() -> bool {
    #[cfg(test)]
    if TEST_MASK_BITS_OFF.get() {
        return true;
    }
    false
}

fn thread_ticket() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_THREAD_TICKET.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_THREAD_TICKET").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_THREAD_TICKET: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_UPPER_ALWAYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static TEST_PARTIAL_COUNTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn upper_always() -> bool {
    #[cfg(test)]
    if TEST_UPPER_ALWAYS.get() {
        return true;
    }
    false
}

fn partial_counted() -> bool {
    #[cfg(test)]
    if TEST_PARTIAL_COUNTED.get() {
        return true;
    }
    false
}

fn packed_layout(elements: &[SigElement], packs: &[(u8, Option<u8>)]) -> PackedLayout {
    let of_row = |r: u8| {
        let mut of: Vec<&SigElement> = elements
            .iter()
            .filter(|e| e.row == Some(u32::from(r)))
            .collect();
        of.sort_by_key(|e| e.col);
        of
    };
    let mut packs = packs.to_vec();
    packs.sort_unstable();
    packs.dedup_by_key(|p| p.0);
    let mut layout: Vec<(u8, u8, Vec<(u8, u8, u8, u8)>)> = Vec::new();
    let mut behind = Vec::new();
    for &(a, b) in &packs {
        let mut placed = Vec::new();
        let mut at = 0u8;
        if !of_row(a).is_empty() {
            for r in [Some(a), b].into_iter().flatten() {
                let of = of_row(r);
                let Some((lead, more)) = of.split_first() else {
                    continue;
                };
                placed.push((at, r, lead.col, lead.cols));
                at += lead.cols.div_ceil(2);
                behind.extend(more.iter().map(|e| (r, e.col, e.cols)));
            }
        }
        layout.push((a, at, placed));
    }
    behind.sort_unstable();
    for (r, col, cols) in behind {
        let need = cols.div_ceil(2);
        if let Some(p) = layout.iter_mut().find(|p| p.1 + need <= 4) {
            p.2.push((p.1, r, col, cols));
            p.1 += need;
        }
    }
    layout.into_iter().map(|(a, _, of)| (a, of)).collect()
}

fn packed_half(
    elements: &[SigElement],
    packs: &[(u8, Option<u8>)],
    a: u8,
    h: u8,
) -> Option<(u8, u8)> {
    let layout = packed_layout(elements, packs);
    let (_, of) = layout.iter().find(|p| p.0 == a)?;
    of.iter().find_map(|&(dword, row, col, cols)| {
        let k = h.checked_sub(2 * dword)?;
        (k < cols).then_some((row, col + k))
    })
}

fn input_packs(io: &StageIo, inputs: &[SigElement]) -> Vec<(u8, Option<u8>)> {
    let StageIo::Ps {
        inputs: entries, ..
    } = io
    else {
        return Vec::new();
    };
    let partners = half_input_partners(io, inputs);
    entries
        .iter()
        .filter(|i| i.fp16 && i.pack2)
        .map(|i| {
            let b = if i.row2 != i.row {
                Some(i.row2)
            } else {
                partners.get(&i.row).copied()
            };
            (i.row, b)
        })
        .collect()
}

fn half_outputs(io: &StageIo, outputs: &[SigElement]) -> HashMap<u8, (bool, Option<u8>)> {
    let entries = match io {
        StageIo::Vs { outputs, .. } => outputs,
        StageIo::Ms(ms) => &ms.outputs,
        _ => return HashMap::new(),
    };
    let per_vertex = || entries.iter().filter(|o| o.param & 0x80 == 0);
    let mut free: Vec<u8> = outputs
        .iter()
        .filter(|e| e.half && e.kind == 0)
        .filter_map(|e| u8::try_from(e.row?).ok())
        .filter(|&r| !per_vertex().any(|o| o.row == r))
        .collect();
    free.sort_unstable();
    free.dedup();
    let mut halves: Vec<_> = per_vertex().filter(|o| o.fp16).collect();
    halves.sort_by_key(|o| o.row);
    halves
        .into_iter()
        .map(|o| {
            let b = o
                .pack2
                .then(|| free.iter().position(|&r| r > o.row))
                .flatten();
            (o.row, (o.pack2, b.map(|i| free.remove(i))))
        })
        .collect()
}

fn half_input_partners(io: &StageIo, inputs: &[SigElement]) -> HashMap<u8, u8> {
    let StageIo::Ps {
        inputs: entries, ..
    } = io
    else {
        return HashMap::new();
    };
    let packed = || entries.iter().filter(|i| i.fp16 && i.pack2);
    let mut free: Vec<u8> = inputs
        .iter()
        .filter(|e| e.half && e.kind == 0)
        .filter_map(|e| u8::try_from(e.row?).ok())
        .filter(|&r| !entries.iter().any(|i| i.row == r))
        .filter(|&r| !packed().any(|i| i.row2 != i.row && i.row2 == r))
        .collect();
    free.sort_unstable();
    free.dedup();
    let mut missing: Vec<_> = packed().filter(|i| i.row2 == i.row).collect();
    missing.sort_by_key(|i| i.row);
    let mut partners = HashMap::new();
    for i in missing {
        if let Some(k) = free.iter().position(|&r| r > i.row) {
            partners.insert(i.row, free.remove(k));
        }
    }
    partners
}

fn unsupported(offset: usize, what: Why) -> Stop {
    Stop::Fail(ShaderError::Unsupported { offset, what })
}

pub(super) fn early_depth(io: &StageIo, outputs: &[SigElement]) -> bool {
    const DEPTH_BEFORE_SHADER: u32 = 1 << 12;
    const EXPORTS: u32 = 0b111 | 1 << 8;
    let StageIo::Ps { db_shader_control, .. } = io else {
        return false;
    };
    db_shader_control & DEPTH_BEFORE_SHADER != 0
        && db_shader_control & EXPORTS == 0
        && !outputs.iter().any(|o| matches!(o.kind, 14 | 17 | 18 | 19 | 20))
}

impl<'a> Lower<'a> {
    fn active_f64_sum(
        &mut self,
        lo: Value,
        hi: Value,
        mask: Value,
        high: bool,
    ) -> Result<V, Why> {
        if self.mask_data == MaskData::None {
            return Err("a wave reduction in a mesh shader");
        }
        let c = self.cur;
        let &m = self
            .x
            .st
            .masks
            .get(&mask)
            .ok_or("a wave reduction's untracked mask")?;
        let on = self.boolean(m, c)?;
        let lo = self.i32_of(lo)?;
        let hi = self.i32_of(hi)?;
        let z = self.s.m.i32(0);
        let lo = self.s.m.select(c, on, lo, z);
        let hi = self.s.m.select(c, on, hi, z);
        self.s.flags |= flags::WAVE_OPS | flags::DOUBLES;
        let f64t = self.s.m.double();
        let i32t = self.s.t.i32;
        let split_ty = self
            .s
            .m
            .named_struct("dx.types.splitdouble", vec![i32t, i32t]);
        let arg = self
            .s
            .op(c, "makeDouble.f64", Attr::ReadNone, f64t, 101, &[lo, hi]);
        let (k0, k0b) = (self.s.m.i8(0), self.s.m.i8(0));
        let sum = self
            .s
            .op(c, "waveActiveOp.f64", Attr::NoUnwind, f64t, 119, &[arg, k0, k0b]);
        let split = self
            .s
            .op(c, "splitDouble.f64", Attr::ReadNone, split_ty, 102, &[sum]);
        let mut r_lo = self.s.m.extract(c, split, 0);
        let mut r_hi = self.s.m.extract(c, split, 1);
        if self.exchange.is_some() {
            if !self.all_lanes(self.cur_ir) {
                need(self.cur_ir);
                return Err("a wave reduction where not every lane runs");
            }
            let (lo0, lo1) = self.exchange_halves(self.cur, r_lo);
            let (hi0, hi1) = self.exchange_halves(self.cur, r_hi);
            let c = self.cur;
            let d0 = self
                .s
                .op(c, "makeDouble.f64", Attr::ReadNone, f64t, 101, &[lo0, hi0]);
            let d1 = self
                .s
                .op(c, "makeDouble.f64", Attr::ReadNone, f64t, 101, &[lo1, hi1]);
            let total = self.s.m.bin(c, Bin::Add, d0, d1);
            let split = self
                .s
                .op(c, "splitDouble.f64", Attr::ReadNone, split_ty, 102, &[total]);
            r_lo = self.s.m.extract(c, split, 0);
            r_hi = self.s.m.extract(c, split, 1);
        }
        Ok(if high { r_hi } else { r_lo })
    }

    fn add_halves(&mut self, a: V, b: V) -> V {
        let c = self.cur;
        let f32t = self.s.t.f32;
        let low = self.s.m.i32(0xFFFF);
        let wide = |l: &mut Self, x: V| {
            let h = l.s.m.bin(c, Bin::And, x, low);
            l.s.op(c, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[h])
        };
        let (fa, fb) = (wide(self, a), wide(self, b));
        let f = self.s.m.bin(c, Bin::Add, fa, fb);
        self.f16_narrow(f)
    }

    fn half_sum(&mut self, x: V) -> Result<V, Why> {
        const WHERE: Why = "a wave sum of 16-bit floats where not every lane runs";
        let threads = self.s.threads.ok_or("a wave sum of 16-bit floats outside compute")?;
        if threads.iter().product::<u32>() % 64 != 0 {
            return Err("a wave sum of 16-bit floats in a wave that is not full");
        }
        if self.local {
            return Err("a wave sum of 16-bit floats in a half-wave");
        }
        let halves = match (&self.exchange, self.s.wave_size) {
            (Some((_, false, _)), _) => true,
            (None, Some(64)) if self.x.p.wave64 => false,
            _ => return Err("a wave sum of 16-bit floats on these waves"),
        };
        let every = if halves {
            self.all_lanes(self.cur_ir)
        } else {
            all_lane_blocks(self.x.st).is_some_and(|all| all.get(self.cur_ir).copied().unwrap_or(false))
        };
        if !every {
            if halves {
                need(self.cur_ir);
                return Err(WHERE);
            }
            super::fired("WAVE-F16-SUM");
            return Ok(self.half_sum_present(x));
        }
        let c = self.cur;
        let i32t = self.s.t.i32;
        let lane = self.s.op(c, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let mut sum = x;
        for step in 0..if halves { 5 } else { 6 } {
            let bit = self.s.m.i32(1 << step);
            let partner = self.s.m.bin(c, Bin::Xor, lane, bit);
            let theirs = self.read_lane(sum, partner);
            sum = self.add_halves(sum, theirs);
        }
        let (high, low, zero) = (self.s.m.i32(0xFFFF_0000), self.s.m.i32(0xFFFF), self.s.m.i32(0));
        let first = self.read_lane(x, zero);
        let first = self.s.m.bin(c, Bin::And, first, high);
        let sum = self.s.m.bin(c, Bin::And, sum, low);
        let mine = self.s.m.bin(c, Bin::Or, first, sum);
        if !halves {
            return Ok(mine);
        }
        let (lo, hi) = self.exchange_halves(c, mine);
        let c = self.cur;
        let total = self.add_halves(lo, hi);
        let total = self.s.m.bin(c, Bin::And, total, low);
        let first = self.s.m.bin(c, Bin::And, lo, high);
        Ok(self.s.m.bin(c, Bin::Or, first, total))
    }

    fn half_sum_present(&mut self, x: V) -> V {
        let c = self.cur;
        let i32t = self.s.t.i32;
        self.s.flags |= flags::WAVE_OPS;
        let four = self.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let here = self.s.m.bool(true);
        let ballot = self.s.op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[here]);
        let (blo, bhi) = (self.s.m.extract(c, ballot, 0), self.s.m.extract(c, ballot, 1));
        let lane = self.s.op(c, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let [zero, k31, k32] = [0, 31, 32].map(|k| self.s.m.i32(k));
        let present = |l: &mut Self, base: V, size: u32| -> V {
            let upper = l.s.m.cmp(c, pred::IUGE, base, k32);
            let word = l.s.m.select(c, upper, bhi, blo);
            let at = l.s.m.bin(c, Bin::And, base, k31);
            let bits = l.s.m.bin(c, Bin::LShr, word, at);
            if size >= 32 {
                bits
            } else {
                let m = l.s.m.i32((1u32 << size) - 1);
                l.s.m.bin(c, Bin::And, bits, m)
            }
        };
        let mut sum = x;
        for step in 0..6u32 {
            let size = 1u32 << step;
            let (bit, run) = (self.s.m.i32(size), self.s.m.i32(!(size - 1)));
            let other = self.s.m.bin(c, Bin::Xor, lane, bit);
            let base = self.s.m.bin(c, Bin::And, other, run);
            let bits = present(self, base, size);
            let first = self.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[bits]);
            let any = self.s.m.cmp(c, pred::NE, bits, zero);
            let first = self.s.m.select(c, any, first, zero);
            let from = self.s.m.bin(c, Bin::Add, base, first);
            let theirs = self.read_lane(sum, from);
            let theirs = self.s.m.select(c, any, theirs, zero);
            sum = self.add_halves(sum, theirs);
        }
        let (high, low, one) = (self.s.m.i32(0xFFFF_0000), self.s.m.i32(0xFFFF), self.s.m.i32(1));
        let lane0 = self.s.m.bin(c, Bin::And, blo, one);
        let lane0 = self.s.m.cmp(c, pred::NE, lane0, zero);
        let first = self.read_lane(x, zero);
        let first = self.s.m.select(c, lane0, first, zero);
        let first = self.s.m.bin(c, Bin::And, first, high);
        let sum = self.s.m.bin(c, Bin::And, sum, low);
        self.s.m.bin(c, Bin::Or, first, sum)
    }

    fn lazy_barycentric(&mut self, v: Value) -> Option<Result<(), Why>> {
        let (kind, index) = self.x.io.inputs.iter().find_map(|&(w, i)| match i {
            Input::Barycentric { kind, index } if w == v => Some((kind, index)),
            _ => None,
        })?;
        let val = self.barycentric(kind, index);
        self.vals.insert(v, val);
        Some(match val {
            Val::Missing(w) => Err(w),
            _ => Ok(()),
        })
    }

    fn barycentric(&mut self, kind: Barycentric, index: u8) -> Val {
        let Some(mode) = interp_mode(kind) else {
            return Val::Missing("pull-model barycentrics");
        };
        if index > 1 {
            return Val::Missing("pull-model barycentrics");
        }
        let bary = |e: &SigElement| e.kind == 28;
        let id = match self
            .s
            .inputs
            .iter()
            .position(|e| bary(e) && (e.interp == mode || e.usage == 0))
        {
            Some(id) => id,
            None => {
                let index = self.s.inputs.iter().filter(|e| bary(e)).count() as u32;
                if index >= 2 {
                    return Val::Missing("barycentrics of a third interpolation mode");
                }
                self.s.inputs.push(SigElement {
                    name: "SV_Barycentrics".into(),
                    index,
                    kind: 28,
                    comp: 9,
                    interp: mode,
                    row: None,
                    col: 0,
                    cols: 3,
                    usage: 0,
                    half: false,
                });
                self.s.inputs.len() - 1
            }
        };
        let e = &mut self.s.inputs[id];
        if e.col != 0 || e.cols < 3 {
            return Val::Missing("a console barycentrics element without i and j");
        }
        e.row = None;
        e.interp = mode;
        self.s.flags |= flags::BARYCENTRICS;
        self.load_any_input(id, index + 1)
    }

    fn i32_of(&mut self, v: Value) -> Result<V, Why> {
        match self.get(v)? {
            Val::I32(x) => Ok(x),
            Val::Bit(x) => Ok(self.s.m.cast(self.cur, Cast::ZExt, x, self.s.t.i32)),
            Val::Missing(w) => Err(w),
        }
    }

    fn user(&mut self, param: usize, dword: u32) -> Val {
        let rp = self.x.native.layout[param];
        match rp.root {
            RootType::ResourceHeap | RootType::SamplerHeap => return Val::I32(self.s.m.i32(0)),
            RootType::Constants | RootType::Table => {}
            _ => return Val::Missing("a root descriptor"),
        }
        let index = u32::from(rp.user_data) + dword - self.user_first();
        self.user_reads.insert(
            index,
            UserData {
                index,
                slot: rp.slot,
                root: rp.root,
                dword,
            },
        );
        Val::I32(self.user_at(index))
    }

    fn user_first(&self) -> u32 {
        if crate::spill::is_spilled(self.x.native) {
            16
        } else {
            0
        }
    }

    fn host_word(&mut self, root: RootType, slot: u8, dword: u32) -> V {
        let known = self
            .user_reads
            .values()
            .find(|u| u.root == root && u.slot == slot && u.dword == dword)
            .map(|u| u.index);
        let index = match known {
            Some(index) => index,
            None => {
                let first = self.user_first();
                let layout = &self.x.native.layout;
                let mut index = layout
                    .iter()
                    .map(|e| u32::from(e.user_data) + e.sgprs)
                    .max()
                    .unwrap_or(0)
                    .saturating_sub(first);
                while self.user_reads.contains_key(&index) {
                    index += 1;
                }
                self.user_reads.insert(
                    index,
                    UserData {
                        index,
                        slot,
                        root,
                        dword,
                    },
                );
                index
            }
        };
        self.user_at(index)
    }

    fn user_at(&mut self, index: u32) -> V {
        self.s.user_data = self.s.user_data.max(index + 1);
        let h = match self.user_data {
            Some(h) => h,
            None => {
                let h = self.s.user_data_handle();
                self.user_data = Some(h);
                h
            }
        };
        let entry = self.s.entry;
        let mut row = self.s.m.i32(index / 4);
        if self.dynamic_rows {
            let zero = match self.zero_word {
                Some(zero) => zero,
                None => {
                    let z = self.s.zero_word_handle();
                    let at = self.s.m.i32(0);
                    let load = self.s.op(entry, "cbufferLoadLegacy.i32", Attr::ReadOnly, self.s.t.cbuf_ret, 59, &[z, at]);
                    let zero = self.s.m.extract(entry, load, 0);
                    self.zero_word = Some(zero);
                    zero
                }
            };
            row = self.s.m.bin(entry, Bin::Add, row, zero);
        }
        let r = self.s.op(
            entry,
            "cbufferLoadLegacy.i32",
            Attr::ReadOnly,
            self.s.t.cbuf_ret,
            59,
            &[h, row],
        );
        self.s.m.extract(entry, r, index % 4)
    }

    fn computed_with(&self, v: Value, depth: u32) -> bool {
        self.x.p.blocks.iter().flat_map(|b| &b.insts).any(|i| {
            if !i.reads.iter().any(|r| r.1 == v) {
                return false;
            }
            let name = i.name();
            let moves = matches!(
                name,
                "s_mov_b32"
                    | "s_mov_b64"
                    | "v_mov_b32"
                    | "v_readfirstlane_b32"
                    | "v_readlane_b32"
                    | "v_writelane_b32"
                    | "v_cndmask_b32"
            );
            match &i.fields {
                Fields::Sop { .. } | Fields::Valu(_) if moves => {
                    depth > 0 && i.writes.iter().any(|w| self.computed_with(w.1, depth - 1))
                }
                Fields::Sop { .. } | Fields::Valu(_) => {
                    !(name.starts_with("v_cmp") || name.starts_with("s_cmp"))
                }
                _ => false,
            }
        })
    }

    fn view_address(&mut self, site: Site, dynamic: bool) -> Option<(V, V)> {
        use super::shader::USER_VIEW_ADDRESS;
        let a = self.scalar.get(&site).copied()?;
        let rp = *self.x.native.layout.get(a.param)?;
        if a.dynamic.is_some()
            && dynamic
            && matches!(rp.root, RootType::Table | RootType::ResourceHeap)
            && a.offset % 32 == 0
            && super::shader::slot_addresses()
        {
            let r = self.slot_view_address(site);
            if r.is_some() {
                super::fired("BUF-3");
            }
            return r;
        }
        if rp.root != RootType::Table || a.dynamic.is_some() || a.offset % 32 != 0 {
            return None;
        }
        let dword = a.offset / 4;
        let used = self
            .x
            .native
            .used
            .iter()
            .filter(|u| {
                u.root == RootType::Table
                    && u.user_data == rp.user_data
                    && u.table_offset_dwords <= dword
            })
            .max_by_key(|u| u.table_offset_dwords)?;
        if used.dwords != 4 || !matches!(used.kind, ResourceType::Srv | ResourceType::Uav) {
            return None;
        }
        let lo = self.host_word(RootType::Other(USER_VIEW_ADDRESS), rp.slot, dword);
        let hi = self.host_word(RootType::Other(USER_VIEW_ADDRESS + 1), rp.slot, dword);
        Some((lo, hi))
    }

    fn slot_view_address(&mut self, site: Site) -> Option<(V, V)> {
        use super::shader::{SLOT_STRIDES_COUNT, SLOT_VIEW_ADDRESSES};
        let slot = self.heap_index(site, 0, false).ok()?;
        self.note_slot(&Source::Loaded {
            load: site,
            first: 0,
        });
        let c = self.cur;
        let i32t = self.s.t.i32;
        let last = self.s.m.i32(SLOT_STRIDES_COUNT - 1);
        let at = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[slot, last]);
        let three = self.s.m.i32(3);
        let byte = self.s.m.bin(c, Bin::Shl, at, three);
        let table = self.s.root_srv_handle(SLOT_VIEW_ADDRESSES);
        let (iu, mask, align) = (self.s.m.undef(i32t), self.s.m.i8(3), self.s.m.i32(4));
        let r = self.s.op(
            c,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            self.s.t.res_ret,
            139,
            &[table, byte, iu, mask, align],
        );
        let lo = self.s.m.extract(c, r, 0);
        let hi = self.s.m.extract(c, r, 1);
        Some((self.as_int(lo), self.as_int(hi)))
    }

    fn counted_view(&self, site: Site, count: u32) -> Option<&'a UsedResource> {
        if !super::by_hash::current_lowering().counted || count != 4 {
            return None;
        }
        let a = self.scalar.get(&site)?;
        if a.dynamic.is_some() || a.offset % 4 != 0 {
            return None;
        }
        let src = Source::Loaded {
            load: site,
            first: 0,
        };
        self.used_kind(&src).filter(|u| {
            u.kind == ResourceType::Srv
                && u.dwords == 4
                && u.stride > 0
                && u.table_offset_dwords == a.offset / 4
        })
    }

    fn address_plus(&mut self, lo: V, hi: V, off: i32) -> (V, V) {
        if off == 0 {
            return (lo, hi);
        }
        let c = self.cur;
        let i32t = self.s.t.i32;
        let k = self.s.m.i32(off as u32);
        let sum = self.s.m.bin(c, Bin::Add, lo, k);
        let wrapped = self
            .s
            .m
            .cmp(c, if off > 0 { pred::IULT } else { pred::IUGT }, sum, lo);
        let one = self.s.m.cast(c, Cast::ZExt, wrapped, i32t);
        let hi = self.s.m.bin(c, if off > 0 { Bin::Add } else { Bin::Sub }, hi, one);
        (sum, hi)
    }

    fn memory(&mut self, lo: V, hi: V, guard: Option<V>) -> (V, V) {
        use super::shader::{MEMORY_FAULTS, MEMORY_PAGES, SLOT_FAULTS, SLOT_MEMORY, USER_MEMORY_BASE};
        let c = self.cur;
        let (i32t, res) = (self.s.t.i32, self.s.t.res_ret);
        let k = |l: &mut Self, v: u32| l.s.m.i32(v);
        let (k16, k8) = (k(self, 16), k(self, 0xFF));
        let low = self.s.m.bin(c, Bin::LShr, lo, k16);
        let high = self.s.m.bin(c, Bin::And, hi, k8);
        let high = self.s.m.bin(c, Bin::Shl, high, k16);
        let page = self.s.m.bin(c, Bin::Or, low, high);
        let last = k(self, MEMORY_PAGES - 1);
        let page = self
            .s
            .op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[page, last]);
        let k3 = k(self, 3);
        let at = self.s.m.bin(c, Bin::Shl, page, k3);
        let directory = self.s.root_srv_handle(SLOT_MEMORY);
        let (iu, both, align) = (self.s.m.undef(i32t), self.s.m.i8(3), k(self, 4));
        let entry = self.s.op(
            c,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            res,
            139,
            &[directory, at, iu, both, align],
        );
        let (copy, start) = (self.s.m.extract(c, entry, 0), self.s.m.extract(c, entry, 1));
        let (copy, start) = (self.as_int(copy), self.as_int(start));
        let zero = k(self, 0);
        let mut missing = self.s.m.cmp(c, pred::EQ, copy, zero);
        if let Some(g) = guard {
            missing = self.s.m.bin(c, Bin::And, missing, g);
        }
        let places = k(self, MEMORY_FAULTS - 1);
        let place = self.s.m.bin(c, Bin::URem, page, places);
        let one = k(self, 1);
        let place = self.s.m.bin(c, Bin::Add, place, one);
        let k2 = k(self, 2);
        let place = self.s.m.bin(c, Bin::Shl, place, k2);
        let faults = self.s.root_uav_handle(SLOT_FAULTS);
        let void = self.s.t.void;
        let mask = self.s.m.i8(1);
        let at = self.begin_guarded(Some(missing));
        self.s.op(
            self.cur,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            void,
            140,
            &[faults, place, iu, page, iu, iu, iu, mask, align],
        );
        self.end_guarded(at, &[]);
        let c = self.cur;
        let base = self.host_word(RootType::Other(USER_MEMORY_BASE), 0, 0);
        let slot = self.s.m.bin(c, Bin::Add, base, copy);
        let h = self.s.heap_handle(c, slot, false, true, (11 | 0x1000, 0));
        let k64k = k(self, 0xFFFF);
        let within = self.s.m.bin(c, Bin::And, lo, k64k);
        let byte = self.s.m.bin(c, Bin::Add, start, within);
        (h, byte)
    }

    fn memory_flat(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let Fields::Flat {
            dst,
            addr,
            data,
            saddr,
            offset,
            lds,
            cache,
        } = &inst.fields
        else {
            unreachable!()
        };
        if *lds || !matches!(saddr, None | Some(Operand::Scalar { code: NULL, .. })) {
            return Err("a global address with a scalar base");
        }
        let Some(Operand::Vector { reg: areg, .. }) = *addr else {
            return Err("a global address not in VGPRs");
        };
        let word = |l: &mut Self, k: u8| -> Result<V, Why> {
            let v = inst.read(Reg::V(areg + k)).ok_or("a global address")?;
            l.i32_of(v)
        };
        let (lo, hi) = (word(self, 0)?, word(self, 1)?);
        let (lo, hi) = self.address_plus(lo, hi, i32::from(*offset));
        let guard = self.guard(b, i)?;
        let (i32t, res, void) = (self.s.t.i32, self.s.t.res_ret, self.s.t.void);
        let iu = self.s.m.undef(i32t);
        let align = self.s.m.i32(4);
        let name = inst.name();
        let count = |rest: &str| match rest {
            "dword" => Ok(1u8),
            "dwordx2" => Ok(2),
            "dwordx3" => Ok(3),
            "dwordx4" => Ok(4),
            _ => Err(name),
        };
        if let Some(rest) = name.strip_prefix("global_load_") {
            let n = count(rest)?;
            let Some(Operand::Vector { reg, .. }) = *dst else {
                return Err("a global load result");
            };
            let (h, byte) = self.memory(lo, hi, guard);
            let c = self.cur;
            let mask = self.s.m.i8((1u8 << n) - 1);
            let r = self.s.op(
                c,
                "rawBufferLoad.f32",
                Attr::ReadOnly,
                res,
                139,
                &[h, byte, iu, mask, align],
            );
            for k in 0..n {
                let x = self.s.m.extract(c, r, u32::from(k));
                let x = self.as_int(x);
                self.write(inst, Reg::V(reg + k), x, guard);
            }
            return Ok(());
        }
        if let Some(rest) = name.strip_prefix("global_store_") {
            let n = count(rest)?;
            let d = data.as_ref().ok_or("global store data")?;
            let vals = self.vgprs(inst, d, n)?;
            let (h, byte) = self.memory(lo, hi, guard);
            let mut args = vec![h, byte, iu];
            args.extend(&vals);
            args.resize(3 + 4, iu);
            args.push(self.s.m.i8((1u8 << n) - 1));
            args.push(align);
            let at = self.begin_guarded(guard);
            self.s
                .op(self.cur, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &args);
            self.end_guarded(at, &[]);
            return Ok(());
        }
        let Some(op) = name.strip_prefix("global_atomic_") else {
            return Err(name);
        };
        let d = data.as_ref().ok_or("global atomic data")?;
        let v = self.vgprs(inst, d, 1)?[0];
        let back = match (*dst, cache.glc) {
            (Some(Operand::Vector { reg, .. }), true) => Some(reg),
            _ => None,
        };
        let old = match back.and_then(|reg| inst.read(Reg::V(reg))) {
            Some(x) => self.i32_of(x)?,
            None => self.s.m.i32(0),
        };
        let (h, byte) = self.memory(lo, hi, guard);
        let c = self.cur;
        let simple = match op {
            "add" => Some((0, v)),
            "sub" => {
                let zero = self.s.m.i32(0);
                Some((0, self.s.m.bin(c, Bin::Sub, zero, v)))
            }
            "and" => Some((1, v)),
            "or" => Some((2, v)),
            "xor" => Some((3, v)),
            "smin" => Some((4, v)),
            "smax" => Some((5, v)),
            "umin" => Some((6, v)),
            "umax" => Some((7, v)),
            "swap" => Some((8, v)),
            "fmin" | "fmax" => None,
            _ => return Err(name),
        };
        let at = self.begin_guarded(guard);
        let was = match simple {
            Some((code, x)) => {
                let code = self.s.m.i32(code);
                self.s.op(
                    self.cur,
                    "atomicBinOp.i32",
                    Attr::NoUnwind,
                    i32t,
                    78,
                    &[h, code, byte, iu, iu, x],
                )
            }
            None => {
                let head = self.cur;
                let mask = self.s.m.i8(1);
                let first = self.s.op(
                    head,
                    "rawBufferLoad.f32",
                    Attr::ReadOnly,
                    res,
                    139,
                    &[h, byte, iu, mask, align],
                );
                let first = self.s.m.extract(head, first, 0);
                let first = self.as_int(first);
                let (pass, done) = (self.s.m.new_block(), self.s.m.new_block());
                self.s.m.terminate(head, Term::Br(pass));
                self.cur = pass;
                let seen = self.s.m.phi(pass, i32t);
                let n = self.s.m.phi(pass, i32t);
                let (f32t, fv) = (self.s.t.f32, self.as_float(v));
                let fseen = self.as_float(seen);
                let pick = if op == "fmin" { 36 } else { 35 };
                let wanted = self
                    .s
                    .op(pass, "binary.f32", Attr::ReadNone, f32t, pick, &[fseen, fv]);
                let wanted = self.as_int(wanted);
                let found = self.s.op(
                    pass,
                    "atomicCompareExchange.i32",
                    Attr::NoUnwind,
                    i32t,
                    79,
                    &[h, byte, iu, iu, seen, wanted],
                );
                let one = self.s.m.i32(1);
                let n1 = self.s.m.bin(pass, Bin::Add, n, one);
                let lost = self.s.m.cmp(pass, pred::NE, found, seen);
                let limit = self.s.m.i32(1 << 16);
                let more = self.s.m.cmp(pass, pred::IULT, n1, limit);
                let again = self.s.m.bin(pass, Bin::And, lost, more);
                self.s.m.terminate(pass, Term::CondBr(again, pass, done));
                let zero = self.s.m.i32(0);
                self.s.m.set_phi(seen, vec![(first, head), (found, pass)]);
                self.s.m.set_phi(n, vec![(zero, head), (n1, pass)]);
                self.cur = done;
                found
            }
        };
        let was = self.end_guarded(at, &[(was, old)])[0];
        if let Some(reg) = back {
            self.write(inst, Reg::V(reg), was, None);
        }
        Ok(())
    }

    fn memory_smem(&mut self, inst: &Inst) -> Result<(), Why> {
        let Fields::Smem {
            data: Some(Operand::Scalar { code, .. }),
            base: Operand::Scalar { code: base, .. },
            offset,
            soffset,
            ..
        } = inst.fields
        else {
            return Err("a scalar load from memory");
        };
        let count = match inst.name().strip_prefix("s_load_dword") {
            Some("") => 1u8,
            Some("x2") => 2,
            Some("x4") => 4,
            Some("x8") => 8,
            Some("x16") => 16,
            _ => return Err("a scalar memory access by address"),
        };
        let word = |l: &mut Self, k: u8| -> Result<V, Why> {
            let v = inst.read(Reg::S(base + k)).ok_or("an address not in SGPRs")?;
            l.i32_of(v)
        };
        let (mut lo, mut hi) = (word(self, 0)?, word(self, 1)?);
        let c = self.cur;
        let (i32t, res) = (self.s.t.i32, self.s.t.res_ret);
        if !matches!(soffset, Operand::Scalar { code: NULL, .. }) {
            let so = self.operand(inst, &soffset)?;
            let sum = self.s.m.bin(c, Bin::Add, lo, so);
            let carry = self.s.m.cmp(c, pred::IULT, sum, lo);
            let carry = self.s.m.cast(c, Cast::ZExt, carry, i32t);
            hi = self.s.m.bin(c, Bin::Add, hi, carry);
            lo = sum;
        }
        let (iu, align) = (self.s.m.undef(i32t), self.s.m.i32(4));
        for first in (0..count).step_by(4) {
            let n = (count - first).min(4);
            let (lo, hi) = self.address_plus(lo, hi, offset + 4 * i32::from(first));
            let (h, byte) = self.memory(lo, hi, None);
            let c = self.cur;
            let mask = self.s.m.i8((1u8 << n) - 1);
            let r = self.s.op(
                c,
                "rawBufferLoad.f32",
                Attr::ReadOnly,
                res,
                139,
                &[h, byte, iu, mask, align],
            );
            for k in 0..n {
                let x = self.s.m.extract(c, r, u32::from(k));
                let x = self.as_int(x);
                self.write(inst, Reg::S(code + first + k), x, None);
            }
        }
        Ok(())
    }

    fn entry_mask_copied_by(&self, block: usize, lo: Value) -> Option<Value> {
        let inst = self.x.p.blocks[block].insts.iter().find(|i| i.writes.iter().any(|w| w.1 == lo))?;
        let Fields::Sop { src, .. } = &inst.fields else { return None };
        let operand = match (inst.name(), src.as_slice()) {
            ("s_mov_b64", [a]) => a,
            ("s_and_b64" | "s_or_b64", [a, b]) if a == b => a,
            _ => return None,
        };
        let Operand::Scalar { code, .. } = *operand else { return None };
        let source = inst.read(Reg::S(code))?;
        let high = inst.read(Reg::S(code.checked_add(1)?))?;
        (self.x.p.blocks[0].preds.is_empty()
            && self.def_block.get(&source) == Some(&0)
            && self.x.st.highs.get(&high) == Some(&source)
            && self.x.st.active.contains(&source))
        .then_some(source)
    }

    fn mask_origin(&self, v: Value, stack: &mut Vec<Value>) -> Value {
        let st = &self.x.st;
        if st.active.contains(&v) || st.highs.get(&v).is_some_and(|lo| st.active.contains(lo)) || stack.len() > 64 {
            return v;
        }
        let Some(&b) = self.def_block.get(&v) else { return v };
        let block = &self.x.p.blocks[b];
        if let Some(inst) = block.insts.iter().find(|i| i.writes.iter().any(|w| w.1 == v)) {
            let Fields::Sop { dst: Some(Operand::Scalar { code: dst, .. }), src, .. } = &inst.fields else {
                return v;
            };
            let operand = match (inst.name(), src.as_slice()) {
                ("s_mov_b64" | "s_mov_b32", [a]) => a,
                ("s_and_b64" | "s_or_b64" | "s_and_b32" | "s_or_b32", [a, c]) if a == c => a,
                _ => return v,
            };
            let Operand::Scalar { code: from, .. } = *operand else { return v };
            let Some(&(Reg::S(d), _)) = inst.writes.iter().find(|w| w.1 == v) else { return v };
            let Some(source) = d.checked_sub(*dst).and_then(|k| from.checked_add(k)).and_then(|r| inst.read(Reg::S(r)))
            else {
                return v;
            };
            stack.push(v);
            let o = self.mask_origin(source, stack);
            stack.pop();
            return o;
        }
        let Some(phi) = block.phis.iter().find(|p| p.value == v) else { return v };
        if stack.contains(&v) {
            return v;
        }
        stack.push(v);
        let mut one = None;
        let mut trivial = true;
        for &a in &phi.args {
            let o = self.mask_origin(a, stack);
            if o == v {
                continue;
            }
            match one {
                None => one = Some(o),
                Some(x) if x == o => {}
                Some(_) => {
                    trivial = false;
                    break;
                }
            }
        }
        stack.pop();
        match one {
            Some(o) if trivial => o,
            _ => v,
        }
    }

    fn mask_bitwise(&mut self, v: Value) -> Result<Option<V>, Why> {
        let Some(&b) = self.def_block.get(&v) else { return Ok(None) };
        let x = self.x;
        let Some(inst) = x.p.blocks[b].insts.iter().find(|i| i.writes.iter().any(|w| w.1 == v)) else {
            return Ok(None);
        };
        let Fields::Sop { dst: Some(Operand::Scalar { code: dst, .. }), src, .. } = &inst.fields else {
            return Ok(None);
        };
        let name = inst.name();
        let wide = name.ends_with("_b64");
        let Some(base) = name.strip_suffix("_b32").or_else(|| name.strip_suffix("_b64")) else {
            return Ok(None);
        };
        let (op, not_second, not_result) = match base {
            "s_and" => (Bin::And, false, false),
            "s_or" => (Bin::Or, false, false),
            "s_xor" => (Bin::Xor, false, false),
            "s_andn2" => (Bin::And, true, false),
            "s_orn2" => (Bin::Or, true, false),
            "s_nand" => (Bin::And, false, true),
            "s_nor" => (Bin::Or, false, true),
            "s_xnor" => (Bin::Xor, false, true),
            _ => return Ok(None),
        };
        let [a, c] = src.as_slice() else { return Ok(None) };
        let Some(&(Reg::S(d), _)) = inst.writes.iter().find(|w| w.1 == v) else { return Ok(None) };
        let Some(k) = d.checked_sub(*dst).filter(|&k| k <= u8::from(wide)) else { return Ok(None) };
        let at = if b == self.cur_ir { self.cur } else { self.tail[b].ok_or("a lane mask written after its use")? };
        let first = self.mask_operand(inst, a, k, at)?;
        let second = self.mask_operand(inst, c, k, at)?;
        let all = self.s.m.i32(u32::MAX);
        let second = if not_second { self.s.m.bin(at, Bin::Xor, second, all) } else { second };
        let r = self.s.m.bin(at, op, first, second);
        Ok(Some(if not_result { self.s.m.bin(at, Bin::Xor, r, all) } else { r }))
    }

    fn mask_operand(&mut self, inst: &Inst, op: &Operand, k: u8, at: usize) -> Result<V, Why> {
        match *op {
            Operand::Scalar { code: NULL, .. } => Ok(self.s.m.i32(0)),
            Operand::Scalar { code, .. } => {
                let reg = code.checked_add(k).ok_or("an operand")?;
                let v = inst.read(Reg::S(reg)).ok_or("an unread operand")?;
                match self.get(v)? {
                    Val::I32(x) => Ok(x),
                    Val::Bit(x) => Ok(self.s.m.cast(at, Cast::ZExt, x, self.s.t.i32)),
                    Val::Missing(w) => Err(w),
                }
            }
            Operand::Const(c) => {
                let x = crate::resource::inline(c).ok_or("a special operand (vccz, execz, scc, lds_direct)")?;
                let high = if (x as i32) < 0 { u32::MAX } else { 0 };
                Ok(self.s.m.i32(if k == 0 { x } else { high }))
            }
            Operand::Literal(x) if k == 0 => Ok(self.s.m.i32(x)),
            _ => Err("the high dword of a literal in a lane mask's operation"),
        }
    }

    fn unary(&mut self, op: u32, f: V) -> V {
        self.s.op(
            self.cur,
            "unary.f32",
            Attr::ReadNone,
            self.s.t.f32,
            op,
            &[f],
        )
    }

    fn binary(&mut self, op: u32, a: V, b: V) -> V {
        self.s.op(
            self.cur,
            "binary.f32",
            Attr::ReadNone,
            self.s.t.f32,
            op,
            &[a, b],
        )
    }

    fn max_min(&mut self, max: bool, a: V, b: V) -> V {
        use min_max::{Form, count};
        if native_float::takes() {
            native_float::note(native_float::Taken::MaxMin);
            return self.binary(if max { 35 } else { 36 }, a, b);
        }
        let forms = min_max::on();
        let ftz = super::shader::fp32_ftz();
        if forms {
            super::fired("ALU-11");
        }
        if forms && ftz && let Some((form, x)) = self.max_min_form(max, a, b) {
            count(form);
            if form == Form::MaxZero {
                return min_max::max_zero(&mut narrow16::Emit(self), x);
            }
            return self.binary(if max { 35 } else { 36 }, a, b);
        }
        count(Form::Fixed);
        min_max::fixed(&mut narrow16::Emit(self), max, a, b, forms, ftz)
    }

    fn max_min_form(&self, max: bool, a: V, b: V) -> Option<(min_max::Form, V)> {
        use min_max::Form;
        let m = &self.s.m;
        if m.same_float(a, b) {
            return Some((Form::Same, a));
        }
        let number = |v: V| {
            m.float_bits(v)
                .is_some_and(|k| k & 0x7F80_0000 != 0 && (k & 0x7F80_0000 != 0x7F80_0000 || k & 0x007F_FFFF == 0))
        };
        if number(a) || number(b) {
            return Some((Form::Constant, a));
        }
        let abs = |v: V| matches!(m.call_of(v), Some(("dx.op.unary.f32", [op, _])) if m.int_value(*op) == Some(6));
        if abs(a) && abs(b) {
            return Some((Form::Abs, a));
        }
        if max {
            if m.float_bits(a) == Some(0) {
                return Some((Form::MaxZero, b));
            }
            if m.float_bits(b) == Some(0) {
                return Some((Form::MaxZero, a));
            }
        }
        None
    }

    fn fmad(&mut self, a: V, b: V, c: V) -> V {
        self.s.op(
            self.cur,
            "tertiary.f32",
            Attr::ReadNone,
            self.s.t.f32,
            46,
            &[a, b, c],
        )
    }

    fn fma16(&mut self, a: V, b: V, c: V) -> V {
        super::fired("ALU-12");
        fops::fma16(&mut narrow16::Emit(self), a, b, c)
    }

    fn f16_narrow(&mut self, f: V) -> V {
        let rtz = self.mode16 == Some(3);
        self.f16_bits(f, rtz)
    }

    fn fp16_export(&mut self, f: V) -> V {
        let h = self.f16_bits(f, true);
        let c = self.cur;
        let f32t = self.s.t.f32;
        self.s.op(c, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[h])
    }

    fn f16_bits(&mut self, f: V, rtz: bool) -> V {
        let x = self.as_int(f);
        if super::shader_opt() & super::bitcode::opt::NARROW != 0 {
            narrow16::short(&mut narrow16::Emit(self), x, rtz)
        } else {
            narrow16::long(&mut narrow16::Emit(self), x, rtz)
        }
    }

    fn med3(&mut self, a: V, b: V, third: V) -> V {
        if native_float::takes() {
            native_float::note(native_float::Taken::Median);
            return native_float::med3(&mut narrow16::Emit(self), a, b, third);
        }
        let c = self.cur;
        let lo = self.binary(36, a, b);
        let hi = self.binary(35, a, b);
        let t = self.binary(36, hi, third);
        let median = self.binary(35, lo, t);
        let least = self.binary(36, lo, third);
        let nan_a = self.is_nan_f32(a);
        let nan_b = self.is_nan_f32(b);
        let nan_3 = self.is_nan_f32(third);
        let nan_ab = self.s.m.bin(c, Bin::Or, nan_a, nan_b);
        let nan = self.s.m.bin(c, Bin::Or, nan_ab, nan_3);
        self.s.m.select(c, nan, least, median)
    }

    fn rcp_rounded(&mut self, a: V, r: V) -> V {
        let c = self.cur;
        let i32t = self.s.t.i32;
        let k = |l: &mut Self, v: u32| l.s.m.i32(v);
        let (ab, rb) = (self.as_int(a), self.as_int(r));
        let (k23, field, one) = (k(self, 23), k(self, 0xFF), k(self, 1));
        let e = self.s.m.bin(c, Bin::LShr, ab, k23);
        let e = self.s.m.bin(c, Bin::And, e, field);
        let e1 = self.s.m.bin(c, Bin::Sub, e, one);
        let top = k(self, RCP_TOP - 1);
        let normal = self.s.m.cmp(c, pred::IULE, e1, top);
        let (frac, hidden) = (k(self, 0x7F_FFFF), k(self, 0x80_0000));
        let ma = self.s.m.bin(c, Bin::And, ab, frac);
        let ma = self.s.m.bin(c, Bin::Or, ma, hidden);
        let k252 = k(self, 252);
        let base = self.s.m.bin(c, Bin::Sub, k252, e);
        let base = self.s.m.bin(c, Bin::Shl, base, k23);
        let magnitude = k(self, 0x7FFF_FFFF);
        let m = self.s.m.bin(c, Bin::And, rb, magnitude);
        let m = self.s.m.bin(c, Bin::Sub, m, base);
        let (lo, hi) = (k(self, 0x80_0001), k(self, 0x100_0000));
        let m = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 37, &[m, lo]);
        let m = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 38, &[m, hi]);
        let d = self.s.m.bin(c, Bin::Mul, ma, m);
        let k11 = k(self, 11);
        let dq = self.s.m.bin(c, Bin::AShr, d, k11);
        let mq = self.s.m.bin(c, Bin::LShr, m, k11);
        let steps = self.s.m.bin(c, Bin::Mul, dq, mq);
        let half = k(self, 1 << 24);
        let steps = self.s.m.bin(c, Bin::Add, steps, half);
        let k25 = k(self, 25);
        let steps = self.s.m.bin(c, Bin::AShr, steps, k25);
        let m = self.s.m.bin(c, Bin::Sub, m, steps);
        let d = self.s.m.bin(c, Bin::Mul, ma, m);
        let d2 = self.s.m.bin(c, Bin::Shl, d, one);
        let zero = k(self, 0);
        let below = self.s.m.bin(c, Bin::Sub, zero, ma);
        let high = self.s.m.cmp(c, pred::SGT, d2, ma);
        let low = self.s.m.cmp(c, pred::SLT, d2, below);
        let high = self.s.m.cast(c, Cast::ZExt, high, i32t);
        let low = self.s.m.cast(c, Cast::ZExt, low, i32t);
        let m = self.s.m.bin(c, Bin::Sub, m, high);
        let m = self.s.m.bin(c, Bin::Add, m, low);
        let sign = k(self, 0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, ab, sign);
        let bits = self.s.m.bin(c, Bin::Add, base, m);
        let bits = self.s.m.bin(c, Bin::Or, bits, sign);
        let bits = self.s.m.select(c, normal, bits, rb);
        self.as_float(bits)
    }

    fn lowered(&mut self, b: Bool, reordered: bool, at: usize) -> Result<V, Why> {
        if b == Bool::TRUE || b == Bool::FALSE {
            return Ok(self.s.m.bool(b == Bool::TRUE));
        }
        if let Some(&v) = self.bools.get(&(at, reordered, b)) {
            return Ok(v);
        }
        let node = if reordered {
            self.reordered.node(b)
        } else {
            self.x.st.bools.node(b)
        };
        let (atom, lo, hi) = node.expect("not a constant");
        let a = self.atom(atom, at)?;
        let m = &mut self.s.m;
        let v = match (lo, hi) {
            (Bool::FALSE, Bool::TRUE) => a,
            (Bool::TRUE, Bool::FALSE) => {
                let t = m.bool(true);
                m.bin(at, Bin::Xor, a, t)
            }
            (Bool::FALSE, h) => {
                let h = self.lowered(h, reordered, at)?;
                self.s.m.bin(at, Bin::And, a, h)
            }
            (l, Bool::TRUE) => {
                let l = self.lowered(l, reordered, at)?;
                self.s.m.bin(at, Bin::Or, a, l)
            }
            (l, h) => {
                let l = self.lowered(l, reordered, at)?;
                let h = self.lowered(h, reordered, at)?;
                self.s.m.select(at, a, h, l)
            }
        };
        self.bools.insert((at, reordered, b), v);
        Ok(v)
    }

    fn wave_base(&mut self) -> Option<V> {
        if self.halves_rounded {
            return None;
        }
        let slot = self.halves.or(self.ticket)?;
        if let Some(v) = self.wave_base {
            return Some(v);
        }
        let (e, i32t) = (self.s.entry, self.s.t.i32);
        let lds = self.s.lds();
        let k = self.s.m.i32(slot);
        let ptr = self.s.m.element(e, lds, k);
        let zero = self.s.m.i32(0);
        self.s.m.store(e, ptr, zero);
        self.group_sync(e);
        let lane = self.s.op(e, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let first = self.s.m.cmp(e, pred::EQ, lane, zero);
        let k32 = self.s.m.i32(32);
        let group = self.s.threads.map_or(0, |t| t.iter().product::<u32>());
        let whole = group.is_multiple_of(32) || partial_counted();
        if self.ticket.is_some() || !whole {
            super::fired("ALU-4");
        }
        let base = if whole {
            let add = self.s.m.select(e, first, k32, zero);
            let ptr = self.s.m.element(e, lds, k);
            let old = self.s.m.atomic(e, Rmw::Add, ptr, add);
            self.s.op(e, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[old])
        } else {
            let yes = self.s.m.bool(true);
            let lanes = self.s.op(e, "waveAllOp", Attr::NoUnwind, i32t, 135, &[yes]);
            let full = self.s.m.cmp(e, pred::EQ, lanes, k32);
            let take = self.s.m.bin(e, Bin::And, first, full);
            let add = self.s.m.select(e, take, k32, zero);
            let ptr = self.s.m.element(e, lds, k);
            let old = self.s.m.atomic(e, Rmw::Add, ptr, add);
            let taken = self.s.op(e, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[old]);
            let last = self.s.m.i32(group / 32 * 32);
            self.s.m.select(e, full, taken, last)
        };
        self.s.flags |= flags::WAVE_OPS;
        self.wave_base = Some(base);
        Some(base)
    }

    fn console_thread(&mut self) -> V {
        let (e, i32t) = (self.s.entry, self.s.t.i32);
        let lane = self.s.op(e, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        if let Some(base) = self.wave_base() {
            return self.s.m.bin(e, Bin::Add, base, lane);
        }
        let flat = self.s.op(e, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let first = self.s.op(e, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[flat]);
        let wave = self.s.wave_size.unwrap_or(32);
        let mask = self.s.m.i32(!(wave - 1));
        let base = self.s.m.bin(e, Bin::And, first, mask);
        self.s.m.bin(e, Bin::Add, base, lane)
    }

    fn console_lane(&mut self) -> V {
        if self.exchange.is_none() {
            return self.lane_index();
        }
        if let Some(v) = self.clane {
            return v;
        }
        let (e, i32t) = (self.s.entry, self.s.t.i32);
        let f = self.console_thread();
        let _ = i32t;
        let k63 = self.s.m.i32(63);
        let cl = self.s.m.bin(e, Bin::And, f, k63);
        self.s.flags |= flags::WAVE_OPS;
        self.clane = Some(cl);
        cl
    }

    fn group_sync(&mut self, block: usize) {
        let ir = self.ir_block(block);
        self.sync(block, ir, MEETING_MODE, true);
    }

    fn sync(&mut self, block: usize, ir: usize, mode: u32, ours: bool) {
        self.meets.push(ir);
        let at = (block != self.s.entry).then_some(ir);
        let apart = block == self.cur && self.apart > 0;
        self.syncs.push((at, apart, ours));
        let mode = self.s.m.i32(mode);
        let void = self.s.t.void;
        self.s.op(block, "barrier", Attr::NoDuplicate, void, 80, &[mode]);
    }

    fn barriers_together(&self) -> Result<(), Stop> {
        if self.syncs.is_empty() || self.x.native.stage != HwStage::Cs || lds_lockstep() {
            return Ok(());
        }
        let st = self.x.st;
        let blocks = match &self.together_blocks {
            Some(b) => b.clone(),
            None => match (all_lane_blocks(st), own_loop_tests(st)) {
                (Some(all), Some(tests)) => all.iter().zip(&tests).map(|(&a, &t)| a && !t).collect(),
                _ => return Ok(()),
            },
        };
        let split = self.split_lds || self.exchange.is_some();
        for &(ir, apart, ours) in &self.syncs {
            if !apart && ir.is_none_or(|b| blocks.get(b).copied().unwrap_or(false)) {
                continue;
            }
            super::fired(if ours { "TILES-BARRIER-APART" } else { "TILES-GUEST-BARRIER-APART" });
            if !ours && !split {
                continue;
            }
            let p = self.x.p;
            let offset = match ir {
                Some(b) => {
                    need(b);
                    p.blocks[b].insts.last().map_or(p.blocks[b].offset, |i| i.machine.offset)
                }
                None => 0,
            };
            return Err(unsupported(offset, BARRIER_APART));
        }
        Ok(())
    }

    fn ir_block(&self, block: usize) -> usize {
        if block == self.cur {
            return self.cur_ir;
        }
        (0..self.tail.len())
            .find(|&b| self.tail[b] == Some(block) || self.block[b] == Some(block))
            .unwrap_or(self.cur_ir)
    }

    fn has_upper(&mut self) -> Option<V> {
        let group = self.s.threads?.iter().product::<u32>();
        let tail = group % 64;
        if upper_always() || group <= 32 || tail == 0 || tail > 32 || self.exchange.is_none() {
            return None;
        }
        super::fired("ALU-6");
        if let Some(v) = self.has_upper {
            return Some(v);
        }
        let e = self.s.entry;
        let thread = self.console_thread();
        let not63 = self.s.m.i32(!63);
        let first = self.s.m.bin(e, Bin::And, thread, not63);
        let k32 = self.s.m.i32(32);
        let upper = self.s.m.bin(e, Bin::Add, first, k32);
        let n = self.s.m.i32(group);
        let v = self.s.m.cmp(e, pred::IULT, upper, n);
        self.has_upper = Some(v);
        Some(v)
    }

    fn lane_in_group(&mut self, at: usize, lane: V) -> Option<V> {
        let group = self.s.threads?.iter().product::<u32>();
        if group.is_multiple_of(64) || upper_always() || self.exchange.is_none() {
            return None;
        }
        super::fired("ALU-6");
        let e = self.s.entry;
        let thread = self.console_thread();
        let not63 = self.s.m.i32(!63);
        let first = self.s.m.bin(e, Bin::And, thread, not63);
        let named = self.s.m.bin(at, Bin::Add, first, lane);
        let n = self.s.m.i32(group);
        Some(self.s.m.cmp(at, pred::IULT, named, n))
    }

    fn exchange_halves(&mut self, at: usize, mine: V) -> (V, V) {
        let Some((slot, small, _)) = self.exchange.as_ref().map(|(a, b, _)| (*a, *b, ())) else {
            let z = self.s.m.i32(0);
            return (mine, z);
        };
        if small {
            let z = self.s.m.i32(0);
            return (mine, z);
        }
        if self.local {
            let cl = self.console_lane();
            let (k32, z) = (self.s.m.i32(32), self.s.m.i32(0));
            let upper = self.s.m.cmp(at, pred::IUGE, cl, k32);
            let lo = self.s.m.select(at, upper, z, mine);
            let hi = self.s.m.select(at, upper, mine, z);
            return (lo, hi);
        }
        let pair = self.exchange_pair(slot);
        let cl = self.console_lane();
        let five = self.s.m.i32(5);
        let half = self.s.m.bin(at, Bin::LShr, cl, five);
        let index = self.s.m.bin(at, Bin::Add, pair, half);
        let lds = self.s.lds();
        let ptr = self.s.m.element(at, lds, index);
        self.s.m.store(at, ptr, mine);
        self.group_sync(at);
        let one = self.s.m.i32(1);
        let k1 = self.s.m.bin(at, Bin::Add, pair, one);
        let p0 = self.s.m.element(at, lds, pair);
        let p1 = self.s.m.element(at, lds, k1);
        let lo = self.s.m.load(at, p0);
        let hi = self.s.m.load(at, p1);
        self.group_sync(at);
        let hi = match self.has_upper() {
            Some(upper) => {
                let z = self.s.m.i32(0);
                self.s.m.select(at, upper, hi, z)
            }
            None => hi,
        };
        (lo, hi)
    }

    fn exchange_pair(&mut self, slot: u32) -> V {
        if let Some(v) = self.pair {
            return v;
        }
        let e = self.s.entry;
        let thread = self.console_thread();
        let six = self.s.m.i32(6);
        let wave = self.s.m.bin(e, Bin::LShr, thread, six);
        let one = self.s.m.i32(1);
        let twice = self.s.m.bin(e, Bin::Shl, wave, one);
        let base = self.s.m.i32(slot);
        let v = self.s.m.bin(e, Bin::Add, base, twice);
        self.pair = Some(v);
        v
    }

    fn scc_some(&mut self, scc: Value) -> Result<V, Why> {
        let &m = self.x.st.scc_some.get(&scc).ok_or(LANE_MASK)?;
        if !self.console_lanes || self.local || self.exchange.is_none() && self.halves.is_some() {
            return Err(LANE_MASK);
        }
        let made = self.def_block.get(&scc).copied();
        let at = match made {
            None => self.s.entry,
            Some(b) if b == self.cur_ir => self.cur,
            Some(b) => self.tail[b].ok_or("a lane mask written after its use")?,
        };
        let bit = self.boolean(m, at)?;
        let (i1t, i32t) = (self.s.t.i1, self.s.t.i32);
        let some = self.s.op(at, "waveAnyTrue", Attr::NoUnwind, i1t, 113, &[bit]);
        self.s.flags |= flags::WAVE_OPS;
        if !self.exchange.as_ref().is_some_and(|e| !e.1) {
            return Ok(some);
        }
        if !made.is_none_or(|b| self.all_lanes(b)) {
            need(made.unwrap_or(0));
            return Err("a lane mask exchanged where not every lane runs");
        }
        let some = self.s.m.cast(at, Cast::ZExt, some, i32t);
        let (lo, hi) = self.exchange_halves(at, some);
        let both = self.s.m.bin(at, Bin::Or, lo, hi);
        let z = self.s.m.i32(0);
        Ok(self.s.m.cmp(at, pred::NE, both, z))
    }

    fn wave_wide(&mut self, b: usize, when: Bool) -> Result<V, Why> {
        const WHY: Why = "a wave-wide branch where not every lane runs";
        let any = self.x.st.wave_any.get(b).copied().flatten().ok_or("a wave-wide branch on a scalar condition")?;
        if self.s.pixel && super::scalar_wave() && super::scalar_wave_pixel() {
            let c = self.cur;
            let mine = self.boolean(when, c)?;
            let t = self.s.m.bool(true);
            let set = if any { mine } else { self.s.m.bin(c, Bin::Xor, mine, t) };
            let i32t = self.s.t.i32;
            let x = self.s.m.cast(c, Cast::ZExt, set, i32t);
            self.s.flags |= flags::WAVE_OPS;
            let mut quad = x;
            for n in 0..4 {
                let k = self.s.m.i32(n);
                let r = self.s.op(c, "quadReadLaneAt.i32", Attr::NoUnwind, i32t, 122, &[x, k]);
                quad = self.s.m.bin(c, Bin::Or, quad, r);
            }
            let z = self.s.m.i32(0);
            let some_here = self.s.m.cmp(c, pred::NE, quad, z);
            let i1t = self.s.t.i1;
            let some = self.s.op(c, "waveAnyTrue", Attr::NoUnwind, i1t, 113, &[some_here]);
            return Ok(if any { some } else { self.s.m.bin(c, Bin::Xor, some, t) });
        }
        if self.exchange.is_none() && self.halves.is_none() && self.console_lanes && self.mask_data == MaskData::Console {
            let c = self.cur;
            let mine = self.boolean(when, c)?;
            let i1t = self.s.t.i1;
            self.s.flags |= flags::WAVE_OPS;
            let (name, code) = if any { ("waveAnyTrue", 113) } else { ("waveAllTrue", 114) };
            return Ok(self.s.op(c, name, Attr::NoUnwind, i1t, code, &[mine]));
        }
        if self.local || !self.exchange.as_ref().is_some_and(|e| !e.1) {
            return Err(WHY);
        }
        if !self.all_lanes(b) {
            need(b);
            return Err(WHY);
        }
        let c = self.cur;
        let mine = self.boolean(when, c)?;
        let set = if any {
            mine
        } else {
            let t = self.s.m.bool(true);
            self.s.m.bin(c, Bin::Xor, mine, t)
        };
        let (i1t, i32t) = (self.s.t.i1, self.s.t.i32);
        let some = self.s.op(c, "waveAnyTrue", Attr::NoUnwind, i1t, 113, &[set]);
        self.s.flags |= flags::WAVE_OPS;
        let some = self.s.m.cast(c, Cast::ZExt, some, i32t);
        let (lo, hi) = self.exchange_halves(c, some);
        let c = self.cur;
        let both = self.s.m.bin(c, Bin::Or, lo, hi);
        let z = self.s.m.i32(0);
        Ok(self.s.m.cmp(c, if any { pred::NE } else { pred::EQ }, both, z))
    }

    fn all_lanes(&self, b: usize) -> bool {
        let Some((_, _, all)) = &self.exchange else {
            return true;
        };
        let every = all.get(b).copied().unwrap_or(false);
        if every && self.rounds.get(b).copied().unwrap_or(false) {
            super::fired("TILES-B");
            ROUNDS.set(true);
            return false;
        }
        every
    }

    fn round(&self, b: usize) -> bool {
        self.exchange.is_some() && self.rounds.get(b).copied().unwrap_or(false)
    }

    fn gone(&mut self, b: usize) -> Result<Option<Gone>, Why> {
        let Some(k) = self.inner.get(b).copied().flatten() else {
            return Ok(None);
        };
        self.gone_site(k)
    }

    fn gone_site(&mut self, k: usize) -> Result<Option<Gone>, Why> {
        if let Some(&r) = self.gone.get(&k) {
            return Ok(Some(r));
        }
        let site = self.left[k].block;
        let around = self.gone(site)?;
        let at = self.tail[site].ok_or("a branch left out that is lowered after its region")?;
        let &left = self.x.st.left.get(&site).ok_or("a branch left out without its lane mask")?;
        let mut leaves = self.boolean(left, at)?;
        if let Some(around) = around {
            leaves = self.s.m.bin(at, Bin::Or, leaves, around.leaves);
        }
        let t = self.s.m.bool(true);
        let stays = self.s.m.bin(at, Bin::Xor, leaves, t);
        let i1t = self.s.t.i1;
        let mut some = self.s.op(at, "waveAnyTrue", Attr::NoUnwind, i1t, 113, &[stays]);
        self.s.flags |= flags::WAVE_OPS;
        let whole = self.every.as_ref().is_some_and(|e| e[site]);
        let ends = self.left[k].ends
            && whole
            && !self.s.pixel
            && matches!(self.s.m.term(at), Some(Term::Br(_)));
        if self.ask.contains(&site)
            && let Some(slot) = self.gone_slot
        {
            if !whole {
                need(site);
                return Err("a branch left out before a meeting where not every lane runs");
            }
            let group = self.s.threads.map_or(0, |t| t.iter().product::<u32>());
            let console = group > 64 && group.is_multiple_of(64) && (ends || self.wavewise.contains(&site));
            let own = match self.gone_own {
                Some(v) => v,
                None => {
                    let e = self.s.entry;
                    let thread = self.console_thread();
                    let five = self.s.m.i32(5);
                    let wave = self.s.m.bin(e, Bin::LShr, thread, five);
                    let base = self.s.m.i32(slot);
                    let v = self.s.m.bin(e, Bin::Add, base, wave);
                    self.gone_own = Some(v);
                    v
                }
            };
            let i32t = self.s.t.i32;
            let lds = self.s.lds();
            let mine = self.s.m.cast(at, Cast::ZExt, some, i32t);
            let ptr = self.s.m.element(at, lds, own);
            self.s.m.store(at, ptr, mine);
            self.group_sync(at);
            let mut all = self.s.m.i32(0);
            if console {
                let base = self.s.m.i32(slot);
                let wave = self.s.m.bin(at, Bin::Sub, own, base);
                let one = self.s.m.i32(1);
                let other = self.s.m.bin(at, Bin::Xor, wave, one);
                let other = self.s.m.bin(at, Bin::Add, base, other);
                for k in [own, other] {
                    let ptr = self.s.m.element(at, lds, k);
                    let x = self.s.m.load(at, ptr);
                    all = self.s.m.bin(at, Bin::Or, all, x);
                }
            } else {
                for w in 0..group.div_ceil(32) {
                    let k = self.s.m.i32(slot + w);
                    let ptr = self.s.m.element(at, lds, k);
                    let x = self.s.m.load(at, ptr);
                    all = self.s.m.bin(at, Bin::Or, all, x);
                }
            }
            self.group_sync(at);
            let z = self.s.m.i32(0);
            some = self.s.m.cmp(at, pred::NE, all, z);
        }
        let mut gone = self.s.m.bin(at, Bin::Xor, some, t);
        if let Some(around) = around
            && !around.ended
        {
            gone = self.s.m.bin(at, Bin::Or, gone, around.gone);
        }
        let live = self.s.m.bin(at, Bin::Xor, gone, t);
        if ends && let Some(Term::Br(next)) = self.s.m.term(at) {
            let end = self.s.m.new_block();
            self.s.m.terminate(end, Term::Ret);
            self.s.m.terminate(at, Term::CondBr(gone, end, next));
            let f = self.s.m.bool(false);
            let r = Gone { gone: f, live: t, leaves, stays, ended: true };
            self.gone.insert(k, r);
            return Ok(Some(r));
        }
        let r = Gone { gone, live, leaves, stays, ended: false };
        self.gone.insert(k, r);
        Ok(Some(r))
    }

    fn wave_skip_vote(&mut self, b: usize, i: usize) -> Result<Option<V>, Why> {
        let p = self.x.p;
        let inst = &p.blocks[b].insts[i];
        if self.s.pixel || !matches!(inst.fields, Fields::Smem { .. }) || !crate::wave_skip::moved(&p.blocks[b], i) {
            return Ok(None);
        }
        if let Some(&vote) = self.voted.get(&b) {
            return Ok(Some(vote));
        }
        let LaneExit::Branch { when, .. } = self.x.st.exits[b] else {
            return Ok(None);
        };
        self.close_span();
        let at = self.cur;
        let out = self.boolean(when, at)?;
        let t = self.s.m.bool(true);
        let mine = self.s.m.bin(at, Bin::Xor, out, t);
        let i1t = self.s.t.i1;
        let vote = self.s.op(at, "waveAnyTrue", Attr::NoUnwind, i1t, 113, &[mine]);
        self.s.flags |= flags::WAVE_OPS;
        self.voted.insert(b, vote);
        Ok(Some(vote))
    }

    fn open_span(&mut self, live: V) {
        if self.span.is_some() {
            return;
        }
        let (then, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(self.cur, Term::CondBr(live, then, join));
        self.span = Some(Span { head: self.cur, join, written: Vec::new() });
        self.cur = then;
        self.apart += 1;
    }

    fn close_span(&mut self) {
        let Some(span) = self.span.take() else { return };
        let tail = self.cur;
        self.s.m.terminate(tail, Term::Br(span.join));
        self.cur = span.join;
        self.apart = self.apart.saturating_sub(1);
        for (v, other) in span.written {
            let inside = match self.vals.get(&v) {
                Some(&Val::I32(x)) | Some(&Val::Bit(x)) => x,
                _ => continue,
            };
            let ty = self.s.m.type_of(inside);
            let phi = self.s.m.phi(span.join, ty);
            self.s.m.set_phi(phi, vec![(inside, tail), (other, span.head)]);
            let val = match self.vals[&v] {
                Val::Bit(_) => Val::Bit(phi),
                _ => Val::I32(phi),
            };
            self.vals.insert(v, val);
            self.floats.remove(&v);
        }
        self.early_flush();
    }

    fn spanned(
        &mut self,
        inst: &Inst,
        live: V,
        lower: impl FnOnce(&mut Self) -> Result<(), Why>,
    ) -> Result<(), Why> {
        self.open_span(live);
        let mut others = Vec::new();
        for &(reg, new) in &inst.writes {
            let old = match reg {
                Reg::V(_) => inst.read(reg),
                _ => None,
            };
            let span = self.span.as_ref().expect("open");
            let kept = old.and_then(|old| {
                span.written.iter().find(|w| w.0 == old).map(|w| w.1).or(match self.vals.get(&old) {
                    Some(&Val::I32(x)) => Some(x),
                    _ => None,
                })
            });
            others.push((new, reg, kept));
        }
        let meets = self.meets.len();
        let r = lower(self);
        if self.meets.len() != meets {
            return Err("a meeting inside a load that a wave with no lane left skips");
        }
        for (new, reg, kept) in others {
            let other = match (self.vals.get(&new), reg) {
                (Some(Val::Bit(_)), _) => self.s.m.bool(false),
                (Some(Val::I32(_)), _) => kept.unwrap_or_else(|| self.s.m.i32(0)),
                _ => continue,
            };
            if let Some(span) = self.span.as_mut() {
                span.written.push((new, other));
            }
        }
        r
    }

    fn settle_left(&mut self) -> Result<(), Stop> {
        if self.left.is_empty() {
            return Ok(());
        }
        let p = self.x.p;
        let offset = |b: usize| p.blocks[b].insts.last().map_or(p.blocks[b].offset, |i| i.machine.offset);
        for site in &self.left {
            let woken = self.x.st.revived.iter().any(|&(x, i)| {
                site.region[x]
                    && !self.sections.get(&x).is_some_and(|s| s.iter().any(|(start, sec)| i >= *start && i < sec.end))
            });
            if woken || self.x.st.leaks.contains(&site.block) {
                return Err(unsupported(offset(site.block), "a branch left out whose region wakes lanes it had masked"));
            }
        }
        let mut more: Vec<usize> = Vec::new();
        loop {
            let before = more.len();
            for (k, site) in self.left.iter().enumerate() {
                if !self.gone.contains_key(&k) || self.ask.contains(&site.block) || more.contains(&site.block) {
                    continue;
                }
                let meets = self.meets.iter().chain(&more).any(|&m| site.region[m]);
                if meets {
                    more.push(site.block);
                }
            }
            if more.len() == before {
                break;
            }
        }
        let held: Vec<usize> = (0..self.left.len())
            .filter(|&k| self.gone.contains_key(&k) && self.alone(k) && !self.steady(k, &more))
            .map(|k| self.left[k].block)
            .collect();
        if !more.is_empty() || !held.is_empty() {
            return Err(Stop::Ask(more, held, Vec::new()));
        }
        let group = self.s.threads.map_or(0, |t| t.iter().product::<u32>());
        let own: Vec<usize> = (0..self.left.len())
            .filter(|&k| {
                let site = self.left[k].block;
                group > 64
                    && group.is_multiple_of(64)
                    && self.gone.contains_key(&k)
                    && self.ask.contains(&site)
                    && !self.wavewise.contains(&site)
                    && self.steady(k, &[])
            })
            .map(|k| self.left[k].block)
            .collect();
        if own.is_empty() { Ok(()) } else { Err(Stop::Ask(Vec::new(), Vec::new(), own)) }
    }

    fn alone(&self, k: usize) -> bool {
        !self.console_lanes && !self.together.contains(&self.left[k].block)
    }

    fn exec_traps(&self) -> Result<(), Stop> {
        if self.x.native.stage != HwStage::Cs {
            return Ok(());
        }
        let p = self.x.p;
        let spared: Vec<usize> = (0..self.left.len()).filter(|&k| self.alone(k)).map(|k| self.left[k].block).collect();
        match exec_clear_loops(p, self.x.st, &spared).first() {
            Some(&b) => {
                super::fired("ALU-1");
                let offset = p.blocks[b].insts.last().map_or(p.blocks[b].offset, |i| i.machine.offset);
                Err(unsupported(offset, EXEC_TRAP))
            }
            None => Ok(()),
        }
    }

    fn steady(&self, k: usize, more: &[usize]) -> bool {
        let p = self.x.p;
        let n = p.blocks.len();
        let site = &self.left[k];
        let Exit::Jump(first) = p.blocks[site.block].exit else {
            return false;
        };
        let meets: Vec<usize> = self.meets.iter().chain(more).copied().filter(|&m| site.region[m]).collect();
        meets.iter().all(|&m| {
            let mut seen = vec![false; n];
            let mut stack = p.blocks[m].exit.successors();
            while let Some(x) = stack.pop() {
                if x == m {
                    return false;
                }
                if seen[x] || !site.region[x] {
                    continue;
                }
                seen[x] = true;
                stack.extend(p.blocks[x].exit.successors());
            }
            let mut seen = vec![false; n];
            let mut stack = vec![first];
            while let Some(x) = stack.pop() {
                if x == m || seen[x] {
                    continue;
                }
                if !site.region[x] || p.blocks[x].exit.successors().is_empty() {
                    return false;
                }
                seen[x] = true;
                stack.extend(p.blocks[x].exit.successors());
            }
            true
        })
    }

    fn quad_lanes(&mut self, v: Value, x: V) -> [V; 3] {
        self.s.flags |= flags::WAVE_OPS;
        let every = self.quad_every.get_or_insert_with(|| all_lane_blocks(self.x.st)).clone();
        let runs = |b: usize| every.as_ref().is_some_and(|e| e.get(b).copied().unwrap_or(false));
        let mut at = if runs(self.cur_ir) {
            self.cur
        } else {
            match self.def_block.get(&v) {
                None => self.s.entry,
                Some(&d) if runs(d) => self.tail[d].unwrap_or(self.cur),
                Some(_) => self.cur,
            }
        };
        let i32t = self.s.t.i32;
        let x = if at == self.cur {
            x
        } else {
            match self.vals.get(&v) {
                Some(&Val::I32(y)) => y,
                Some(&Val::Bit(b)) => self.s.m.cast(at, Cast::ZExt, b, i32t),
                _ => {
                    at = self.cur;
                    x
                }
            }
        };
        let lane = self.s.op(at, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let not3 = self.s.m.i32(!3);
        let first = self.s.m.bin(at, Bin::And, lane, not3);
        let mut r = [x; 3];
        for (k, slot) in r.iter_mut().enumerate() {
            let src = if k == 0 {
                first
            } else {
                let kk = self.s.m.i32(k as u32);
                self.s.m.bin(at, Bin::Or, first, kk)
            };
            *slot = self.s.op(at, "waveReadLaneAt.i32", Attr::NoUnwind, i32t, 117, &[x, src]);
        }
        r
    }

    fn quad_position(&mut self) -> V {
        if let Some(p) = self.quad_pos {
            return p;
        }
        let e = self.s.entry;
        let i32t = self.s.t.i32;
        let lane = self.s.op(e, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let mut pos = self.s.m.i32(0);
        for n in 1..4 {
            let kn = self.s.m.i32(n);
            let theirs = self.s.op(e, "quadReadLaneAt.i32", Attr::NoUnwind, i32t, 122, &[lane, kn]);
            let is = self.s.m.cmp(e, pred::EQ, theirs, lane);
            pos = self.s.m.select(e, is, kn, pos);
        }
        self.quad_pos = Some(pos);
        pos
    }

    fn quad_live(&mut self, v: Value) -> Result<V, Why> {
        if let Some(&q) = self.quad_live.get(&v) {
            return Ok(q);
        }
        let t = self.s.m.bool(true);
        let at = self.def_block.get(&v).copied();
        if !self.s.pixel || at != Some(self.cur_ir) {
            return Ok(t);
        }
        if KILLS_GO_ON.get() {
            if self.quad_live_on.insert(v) {
                LIVE_QUADS.with(|n| n.set([n.get()[0], n.get()[1] + 1]));
            }
            return Ok(t);
        }
        let whole = self.quad_whole.get_or_insert_with(|| quad_blocks(self.x.st));
        let live = self.x.st.masks.get(&v).copied();
        let (true, Some(live)) = (whole.as_ref().is_some_and(|w| w[self.cur_ir]), live) else {
            if self.quad_live_on.insert(v) {
                LIVE_QUADS.with(|n| n.set([n.get()[0], n.get()[1] + 1]));
            }
            return Ok(t);
        };
        let c = self.cur;
        let own = self.boolean(live, c)?;
        self.s.flags |= flags::WAVE_OPS;
        let helper = self.s.op(c, "isHelperLane.i1", Attr::ReadOnly, self.s.t.i1, 221, &[]);
        let not_helper = self.s.m.bin(c, Bin::Xor, helper, t);
        let own = self.s.m.bin(c, Bin::And, own, not_helper);
        let own = self.s.m.cast(c, Cast::ZExt, own, self.s.t.i32);
        let mut any = own;
        for n in 0..4 {
            let kn = self.s.m.i32(n);
            let read = self.s.op(c, "quadReadLaneAt.i32", Attr::NoUnwind, self.s.t.i32, 122, &[own, kn]);
            any = self.s.m.bin(c, Bin::Or, any, read);
        }
        let z = self.s.m.i32(0);
        let q = self.s.m.cmp(c, pred::NE, any, z);
        LIVE_QUADS.with(|n| n.set([n.get()[0] + 1, n.get()[1]]));
        self.quad_live.insert(v, q);
        Ok(q)
    }

    fn helper_reads_own(&mut self, own: V, first: V) -> V {
        if !self.s.pixel {
            return first;
        }
        let c = self.cur;
        let helper = self.s.op(c, "isHelperLane.i1", Attr::ReadOnly, self.s.t.i1, 221, &[]);
        self.s.m.select(c, helper, own, first)
    }

    fn first_lane(&mut self, x: V, guard: Option<V>) -> (V, V) {
        let c = self.cur;
        let i32t = self.s.t.i32;
        self.s.flags |= flags::WAVE_OPS;
        let first = self.s.op(c, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[x]);
        let Some(g) = guard else {
            return (first, self.s.m.bool(true));
        };
        let four = self.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let r = self.s.op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[g]);
        let (lo, hi) = (self.s.m.extract(c, r, 0), self.s.m.extract(c, r, 1));
        let (z, k32) = (self.s.m.i32(0), self.s.m.i32(32));
        let flo = self.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[lo]);
        let fhi = self.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 32, &[hi]);
        let fhi = self.s.m.bin(c, Bin::Add, fhi, k32);
        let in_lo = self.s.m.cmp(c, pred::NE, lo, z);
        let in_hi = self.s.m.cmp(c, pred::NE, hi, z);
        let any = self.s.m.bin(c, Bin::Or, in_lo, in_hi);
        let lane = self.s.m.select(c, in_lo, flo, fhi);
        let me = if LANE_PAIRS.get() { z } else { self.s.op(c, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]) };
        let lane = self.s.m.select(c, any, lane, me);
        let at = self.read_lane(x, lane);
        (self.s.m.select(c, any, at, first), any)
    }

    fn read_lane(&mut self, x: V, lane: V) -> V {
        self.s.op(
            self.cur,
            "waveReadLaneAt.i32",
            Attr::NoUnwind,
            self.s.t.i32,
            117,
            &[x, lane],
        )
    }

    fn lane_reads(&mut self, inst: &Inst, x: V, selector: V, lane: V) -> V {
        let b = self.cur_ir;
        if let Some(&r) = self.lane_batch.get(&(b, inst.machine.offset)) {
            return r;
        }
        let (first, per) = self.batch_slots.expect("checked by the caller");
        let insts = &self.x.p.blocks[b].insts;
        let at = insts.iter().position(|q| std::ptr::eq(q, inst)).unwrap_or(insts.len());
        let mut batch: Vec<(usize, V)> = vec![(inst.machine.offset, x)];
        let src0 = self.src0.take();
        for (j, q) in insts.iter().enumerate().skip(at + 1) {
            if batch.len() as u32 == per {
                break;
            }
            let in_section = self.sections.get(&b).is_some_and(|m| m.iter().any(|(&s, sec)| j >= s && j <= sec.end));
            if q.name() != "v_readlane_b32" || in_section {
                continue;
            }
            if let (Ok(xq), Ok(lq)) = (self.src(q, 0), self.src(q, 1))
                && lq == selector
            {
                batch.push((q.machine.offset, xq));
            }
        }
        self.src0 = src0;
        let e = self.s.entry;
        let thread = self.console_thread();
        let six = self.s.m.i32(6);
        let wave = self.s.m.bin(e, Bin::LShr, thread, six);
        let n = self.s.m.i32(per);
        let skip = self.s.m.bin(e, Bin::Mul, wave, n);
        let k0 = self.s.m.i32(first);
        let base = self.s.m.bin(e, Bin::Add, k0, skip);
        let cl = self.console_lane();
        let is = self.s.m.cmp(self.cur, pred::EQ, cl, lane);
        let lds = self.s.lds();
        let guarded = self.begin_guarded(Some(is));
        for (k, &(_, v)) in batch.iter().enumerate() {
            let kk = self.s.m.i32(k as u32);
            let index = self.s.m.bin(self.cur, Bin::Add, base, kk);
            let ptr = self.s.m.element(self.cur, lds, index);
            self.s.m.store(self.cur, ptr, v);
        }
        self.end_guarded(guarded, &[]);
        let c = self.cur;
        self.group_sync(c);
        let there = self.lane_in_group(c, lane);
        let mut mine = x;
        for (k, &(offset, _)) in batch.iter().enumerate() {
            let kk = self.s.m.i32(k as u32);
            let index = self.s.m.bin(c, Bin::Add, base, kk);
            let ptr = self.s.m.element(c, lds, index);
            let r = self.s.m.load(c, ptr);
            let r = match there {
                Some(there) => {
                    let z = self.s.m.i32(0);
                    self.s.m.select(c, there, r, z)
                }
                None => r,
            };
            self.lane_batch.insert((b, offset), r);
            if k == 0 {
                mine = r;
            }
        }
        self.group_sync(c);
        mine
    }

    fn lds_bounded(&mut self, x: V, ok: Option<V>) -> V {
        match ok {
            Some(ok) => {
                let z = self.s.m.i32(0);
                self.s.m.select(self.cur, ok, x, z)
            }
            None => x,
        }
    }

    fn lds_bound(&self) -> Option<u32> {
        lds_bounds().then_some(self.lds_guest)
    }

    fn lds_exchanged_add(&mut self, p: V, data: V) -> V {
        let pre = self.cur;
        let init = self.s.m.load(pre, p);
        let (lp, exit) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(pre, Term::Br(lp));
        let i32t = self.s.t.i32;
        let old = self.s.m.phi(lp, i32t);
        let new = self.s.m.bin(lp, Bin::Add, old, data);
        let prev = self.s.m.cmpxchg(lp, p, old, new);
        let done = self.s.m.cmp(lp, pred::EQ, prev, old);
        self.s.m.set_phi(old, vec![(init, pre), (prev, lp)]);
        self.s.m.terminate(lp, Term::CondBr(done, exit, lp));
        self.cur = exit;
        old
    }

    fn lds_float_min_max(&mut self, p: V, data: V, max: bool) -> V {
        let pre = self.cur;
        let init = self.s.m.load(pre, p);
        let (lp, exit) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(pre, Term::Br(lp));
        let i32t = self.s.t.i32;
        let old = self.s.m.phi(lp, i32t);
        self.cur = lp;
        let new = self.lds_float_pick(old, data, max);
        let prev = self.s.m.cmpxchg(lp, p, old, new);
        let done = self.s.m.cmp(lp, pred::EQ, prev, old);
        self.s.m.set_phi(old, vec![(init, pre), (prev, lp)]);
        self.s.m.terminate(lp, Term::CondBr(done, exit, lp));
        self.cur = exit;
        old
    }

    fn lds_float_pick(&mut self, mem: V, data: V, max: bool) -> V {
        let c = self.cur;
        let k = |l: &mut Self, v: u32| l.s.m.i32(v);
        let (abs_mask, inf, quiet, zero) = (
            k(self, 0x7FFF_FFFF),
            k(self, 0x7F80_0000),
            k(self, 0x40_0000),
            k(self, 0),
        );
        let nan = |l: &mut Self, x: V| {
            let m = l.s.m.bin(c, Bin::And, x, abs_mask);
            l.s.m.cmp(c, pred::IUGT, m, inf)
        };
        let snan = |l: &mut Self, x: V| {
            let n = nan(l, x);
            let q = l.s.m.bin(c, Bin::And, x, quiet);
            let sig = l.s.m.cmp(c, pred::EQ, q, zero);
            l.s.m.bin(c, Bin::And, n, sig)
        };
        let key = |l: &mut Self, x: V| {
            let k31 = l.s.m.i32(31);
            let sign = l.s.m.bin(c, Bin::AShr, x, k31);
            let flip = l.s.m.bin(c, Bin::And, sign, abs_mask);
            l.s.m.bin(c, Bin::Xor, x, flip)
        };
        let (dk, mk) = (key(self, data), key(self, mem));
        let take = self
            .s
            .m
            .cmp(c, if max { pred::SGT } else { pred::SLT }, dk, mk);
        let r = self.s.m.select(c, take, data, mem);
        let (dn, mn) = (nan(self, data), nan(self, mem));
        let r = self.s.m.select(c, mn, data, r);
        let both = self.s.m.bin(c, Bin::And, dn, mn);
        let only_data = {
            let t = self.s.m.bool(true);
            let not_both = self.s.m.bin(c, Bin::Xor, both, t);
            self.s.m.bin(c, Bin::And, dn, not_both)
        };
        let r = self.s.m.select(c, only_data, mem, r);
        let qm = self.s.m.bin(c, Bin::Or, mem, quiet);
        let sm = snan(self, mem);
        let r = self.s.m.select(c, sm, qm, r);
        let qd = self.s.m.bin(c, Bin::Or, data, quiet);
        let sd = snan(self, data);
        self.s.m.select(c, sd, qd, r)
    }

    fn lds_meeting(&mut self) {
        let (c, b) = (self.cur, self.cur_ir);
        self.sync(c, b, MEETING_MODE, true);
    }

    fn dead(&self, v: Value, seen: &mut Vec<Value>) -> bool {
        if self.stale.contains(&v) {
            return true;
        }
        let st = self.x.st;
        if self.mask_data != MaskData::Console
            && (st.masks.contains_key(&v) || st.highs.contains_key(&v))
        {
            return true;
        }
        let Some(&(b, i)) = self.phi_at.get(&v) else {
            return false;
        };
        if seen.contains(&v) {
            return true;
        }
        seen.push(v);
        self.x.p.blocks[b].phis[i]
            .args
            .iter()
            .all(|&a| self.dead(a, seen))
    }

    fn uniform_test(&self, inst: &Inst) -> bool {
        let p = self.x.p;
        let writer = |v: Value| -> Option<&'a Inst> {
            let b = *self.def_block.get(&v)?;
            p.blocks[b]
                .insts
                .iter()
                .find(|i| i.writes.iter().any(|w| w.1 == v))
        };
        let scalar = |i: &Inst, op: &Operand| match *op {
            Operand::Scalar { code, .. } if code != NULL && code != EXEC => i.read(Reg::S(code)),
            _ => None,
        };
        if !inst.name().starts_with("s_bcnt1_i32_") {
            return false;
        }
        let Fields::Sop { src, .. } = &inst.fields else {
            return false;
        };
        let Some(xor) = src.first().and_then(|o| scalar(inst, o)).and_then(writer) else {
            return false;
        };
        let Fields::Sop { src, .. } = &xor.fields else {
            return false;
        };
        if !matches!(xor.name(), "s_xor_b64" | "s_xor_b32")
            || !src
                .iter()
                .any(|o| matches!(o, Operand::Scalar { code: EXEC, .. }))
        {
            return false;
        }
        let Some(cmp) = src.iter().find_map(|o| scalar(xor, o)).and_then(writer) else {
            return false;
        };
        let Fields::Valu(f) = &cmp.fields else {
            return false;
        };
        if !matches!(cmp.name(), "v_cmp_eq_u32" | "v_cmp_eq_i32") || f.sdwa.is_some() || f.dpp.is_some() {
            return false;
        }
        let lanes = f.src.iter().find_map(|o| match *o {
            Operand::Vector { reg, .. } => cmp.read(Reg::V(reg)),
            _ => None,
        });
        let first = f.src.iter().find_map(|o| scalar(cmp, o)).and_then(writer);
        lanes.is_some()
            && first.is_some_and(|fl| {
                fl.name() == "v_readfirstlane_b32"
                    && matches!(&fl.fields, Fields::Valu(g)
                        if matches!(g.src.first(), Some(&Operand::Vector { reg, .. })
                            if fl.read(Reg::V(reg)) == lanes))
            })
    }

    fn unused_descriptor_kind(
        &self,
        inst: &Inst,
        site: Site,
        code: u8,
        count: u32,
    ) -> Option<((u32, u32), Option<u32>, bool, Option<&'a UsedResource>)> {
        #[cfg(test)]
        if TEST_UNUSED_DESCRIPTORS_OFF.get() {
            return None;
        }
        if self.x.res.lane_copied.contains(&site)
            || self.x.res.descriptors.iter().any(|d| {
                d.role == Role::Sampler
                    && d.source.leaves().into_iter().any(
                        |l| matches!(*l, Source::Loaded { load, .. } if load == site),
                    )
            })
        {
            return None;
        }
        let used = self.used_kind(&Source::Loaded {
            load: site,
            first: 0,
        });
        if used.is_some_and(|u| !matches!(u.kind, ResourceType::Srv | ResourceType::Uav)) {
            return None;
        }
        let read = |k: u32| {
            inst.write(Reg::S(code + k as u8))
                .is_some_and(|v| self.readers.insts.get(&v).is_some_and(|r| !r.is_empty()))
        };
        let uav = used.is_some_and(|u| u.kind == ResourceType::Uav);
        let u = if uav { 0x1000 } else { 0 };
        match count {
            8 if (1..5).any(read) && used.is_none_or(|u| u.dwords == 8) => {
                Some(((2 | u, 0x409), Some(2), uav, used))
            }
            4 if read(2) && used.is_none_or(|u| u.dwords == 4) => Some(((11 | u, 0), None, uav, used)),
            _ => None,
        }
    }

    fn root_bias(&mut self, param: usize) -> Option<V> {
        use super::shader::USER_VIEW_BIAS;
        let rp = *self.x.native.layout.get(param)?;
        if rp.root != RootType::Descriptor {
            return None;
        }
        let kind = self
            .x
            .native
            .used
            .iter()
            .find(|u| u.user_data == rp.user_data)
            .map(|u| u.kind);
        let biased = match kind {
            Some(ResourceType::Uav) => true,
            Some(ResourceType::Srv) => crate::spill::is_spilled(self.x.native),
            _ => false,
        };
        biased.then(|| self.host_word(RootType::Other(USER_VIEW_BIAS), rp.slot, 0))
    }

    fn size_handle(&mut self, site: Site, src: &Source, props: (u32, u32)) -> Result<V, Why> {
        match *src {
            Source::Loaded { load, first } if own_size_handle() && !self.x.res.waterfall.loads.contains(&load) => {
                super::fired("MV-BUFSIZE");
                self.loaded_handle(src, load, first, false, props, true)
            }
            _ => self.handle(site, src, false, props),
        }
    }

    fn listed(&mut self, src: &Source, index: V, sampler: bool, props: (u32, u32)) -> V {
        if sampler {
            return index;
        }
        if props != (11, 0) {
            self.note_slot(src);
            return index;
        }
        if self.through_tables(src, false) { self.in_heap(index).1 } else { index }
    }

    fn read_as_numbers(&self, site: Site, inst: &Inst) -> bool {
        let p = self.x.p;
        let r = &self.readers;
        let mut values: HashSet<Value> = inst.writes.iter().map(|w| w.1).collect();
        let mut work: Vec<Value> = values.iter().copied().collect();
        while let Some(v) = work.pop() {
            for &phi in r.phis.get(&v).into_iter().flatten() {
                if values.insert(phi) {
                    work.push(phi);
                }
            }
        }
        let none = HashSet::new();
        let takes = r.taken.get(&site).unwrap_or(&none);
        values.iter().flat_map(|v| r.insts.get(v).into_iter().flatten()).any(|&(b, i)| {
            let at = &p.blocks[b].insts[i];
            !takes.contains(&(b, i)) && {
                let operands = crate::ir::operand_reads(p, at);
                at.reads.iter().any(|r| values.contains(&r.1) && operands.contains(&r.0))
            }
        })
    }

    fn note_slot(&mut self, src: &Source) {
        for leaf in src.leaves() {
            let (Source::Loaded { load, first } | Source::Fetched { load, first }) = leaf else {
                continue;
            };
            let Some(a) = self.scalar.get(load) else {
                continue;
            };
            let Some(rp) = self.x.native.layout.get(a.param) else {
                continue;
            };
            if rp.root != RootType::Table {
                continue;
            }
            let fixed = matches!(leaf, Source::Loaded { .. })
                && a.dynamic.is_none()
                && !self.x.res.waterfall.loads.contains(load);
            let entry = if fixed { (a.offset / 4 + u32::from(*first)) / 8 } else { super::EVERY_ENTRY };
            self.slot_entries.insert((rp.slot, entry));
        }
    }

    fn in_heap(&mut self, entry: V) -> (V, V, V) {
        let c = self.cur;
        let zero = self.s.m.i32(0);
        let top = self.s.m.i32(31);
        let flag = self.s.m.bin(c, Bin::LShr, entry, top);
        let in_heap = self.s.m.cmp(c, pred::NE, flag, zero);
        let heap_view = self.s.m.i32(super::shader::heap_view_slot());
        let slot = self.s.m.select(c, in_heap, heap_view, entry);
        let four = self.s.m.i32(4);
        let offset = self.s.m.bin(c, Bin::Shl, entry, four);
        (in_heap, slot, offset)
    }

    fn through_tables(&self, src: &Source, all: bool) -> bool {
        let mut leaves = Vec::new();
        fn walk<'s>(src: &'s Source, leaves: &mut Vec<&'s Source>) {
            match src {
                Source::Phi { args, .. } | Source::Select { args, .. } | Source::Lanes { args, .. } => {
                    args.iter().for_each(|a| walk(a, leaves));
                }
                Source::LanePhi { args, .. } => args.iter().flatten().for_each(|a| walk(a, leaves)),
                _ => leaves.push(src),
            }
        }
        walk(src, &mut leaves);
        let tabled = |leaf: &&Source| match leaf {
            Source::Loaded { load, .. } | Source::Fetched { load, .. } => self
                .scalar
                .get(load)
                .and_then(|a| self.x.native.layout.get(a.param))
                .is_some_and(|p| p.root == RootType::Table),
            _ => false,
        };
        if all {
            !leaves.is_empty() && leaves.iter().all(tabled)
        } else {
            leaves.iter().any(tabled)
        }
    }

    fn table_constants(&mut self, src: &Source) -> Result<Option<(V, V)>, Why> {
        if !self.through_tables(src, false) {
            return Ok(None);
        }
        if !self.through_tables(src, true) {
            return Err("a constant view chosen between a table's and another descriptor");
        }
        let (entry, per_lane) = match src {
            Source::Loaded { load, first } => {
                let key = (self.cur, *load, *first);
                if let Some(&found) = self.constants.get(&key) {
                    return Ok(Some(found));
                }
                let entry = self.heap_index(*load, *first, false)?;
                (entry, self.x.res.waterfall.loads.contains(load))
            }
            Source::Phi { block, args } => (self.descriptor_phi(*block, args, false, 8)?, false),
            Source::Select { scc, args } => (self.select_index(*scc, args, false)?, false),
            Source::Fetched { .. } | Source::Lanes { .. } | Source::LanePhi { .. } => {
                (self.lane_heap_index(src, false)?, true)
            }
            Source::Built { .. } | Source::Constant(_) => return Ok(None),
        };
        let c = self.cur;
        let zero = self.s.m.i32(0);
        let (in_heap, slot, offset) = self.in_heap(entry);
        let at = self.s.m.select(c, in_heap, offset, zero);
        let h = self.s.heap_handle(c, slot, false, per_lane, (11, 0));
        if let Source::Loaded { load, first } = src {
            self.constants.insert((c, *load, *first), (h, at));
        }
        Ok(Some((h, at)))
    }

    fn constants_row(&mut self, h: V, at: V, row: u32) -> V {
        let c = self.cur;
        let k = self.s.m.i32(row << 4);
        let byte = self.s.m.bin(c, Bin::Add, at, k);
        let iu = self.s.m.undef(self.s.t.i32);
        let mask = self.s.m.i8(15);
        let align = self.s.m.i32(4);
        self.s.op(
            c,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            self.s.t.res_ret,
            139,
            &[h, byte, iu, mask, align],
        )
    }

    fn constants_dword(&mut self, h: V, at: V, a: V) -> V {
        let c = self.cur;
        let whole = self.s.m.i32(!3);
        let a = self.s.m.bin(c, Bin::And, a, whole);
        let byte = self.s.m.bin(c, Bin::Add, at, a);
        let iu = self.s.m.undef(self.s.t.i32);
        let mask = self.s.m.i8(1);
        let align = self.s.m.i32(4);
        let r = self.s.op(
            c,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            self.s.t.res_ret,
            139,
            &[h, byte, iu, mask, align],
        );
        let x = self.s.m.extract(c, r, 0);
        self.as_int(x)
    }

    fn note_constants(&mut self, src: &Source, end: Option<u32>) {
        let Some(place) = self.table_place(src) else {
            return;
        };
        let e = self.constant_reads.entry(place).or_insert((0, 0));
        match end {
            Some(end) => e.0 = e.0.max(end),
            None => e.1 += 1,
        }
    }

    fn chosen_samplers(
        &mut self,
        site: Site,
        src: &Source,
        props: (u32, u32),
    ) -> Result<Option<(Vec<V>, V)>, Why> {
        const WHY: Why = "a descriptor chosen by control flow";
        let Source::Phi { block, args } = src else {
            return Ok(None);
        };
        if !super::by_hash::current_lowering().chosen_samplers
            || !args.iter().all(|a| matches!(a, Source::Constant(w) if w.len() >= 4))
        {
            return Ok(None);
        }
        let p = self.x.p;
        let mut kinds: Vec<&Source> = Vec::new();
        let mut handles = Vec::new();
        let mut incoming = Vec::new();
        for (&q, arg) in p.blocks[*block].preds.iter().zip(args) {
            if self.block[q].is_none() {
                continue;
            }
            let tail = self.tail[q].ok_or(WHY)?;
            let at = self.edges.get(&(q, *block)).copied().unwrap_or(tail);
            let n = match kinds.iter().position(|k| *k == arg) {
                Some(n) => n,
                None => {
                    handles.push(self.handle(site, arg, true, props)?);
                    kinds.push(arg);
                    kinds.len() - 1
                }
            };
            incoming.push((self.s.m.i32(n as u32), at));
        }
        if handles.is_empty() {
            return Err(WHY);
        }
        let join = self.block[*block].ok_or(WHY)?;
        let phi = self.s.m.phi(join, self.s.t.i32);
        self.s.m.set_phi(phi, incoming);
        Ok(Some((handles, phi)))
    }

    fn no_buffer_slot(&mut self, src: &Source, load: Site, first: u8, props: (u32, u32), stride: V) -> Result<V, Why> {
        let null = null_slot();
        if null == 0 {
            return self.loaded_handle(src, load, first, false, props, false);
        }
        super::fired("ZERO-STRIDE-NULL");
        let c = self.cur;
        let index = self.heap_index(load, first, false)?;
        let index = self.listed(src, index, false, props);
        let i32t = self.s.t.i32;
        let zero = self.s.m.i32(0);
        let none = self.s.m.cmp(c, pred::EQ, stride, zero);
        let all = self.s.m.cast(c, Cast::SExt, none, i32t);
        let index = self.s.m.bin(c, Bin::Or, index, all);
        let end = self.s.m.i32(null);
        let index = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[index, end]);
        let per_lane = self.x.res.waterfall.loads.contains(&load);
        Ok(self.s.heap_handle(c, index, false, per_lane, props))
    }

    fn slot_stride(&mut self, src: &Source) -> Result<Option<V>, Why> {
        let Source::Loaded { load, first } = src else {
            return Ok(None);
        };
        let heap = self
            .scalar
            .get(load)
            .and_then(|a| self.x.native.layout.get(a.param))
            .is_some_and(|p| p.root == RootType::ResourceHeap);
        if !heap {
            return Ok(None);
        }
        let key = (self.cur, *load, *first);
        if let Some(&v) = self.strides.get(&key) {
            return Ok(Some(v));
        }
        let c = self.cur;
        let slot = self.heap_index(*load, *first, false)?;
        let last = self.s.m.i32(super::shader::SLOT_STRIDES_COUNT - 1);
        let i32t = self.s.t.i32;
        let slot = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[slot, last]);
        let two = self.s.m.i32(2);
        let byte = self.s.m.bin(c, Bin::Shl, slot, two);
        let h = self.s.root_srv_handle(super::shader::SLOT_STRIDES);
        let iu = self.s.m.undef(self.s.t.i32);
        let mask = self.s.m.i8(1);
        let align = self.s.m.i32(4);
        let r = self.s.op(
            c,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            self.s.t.res_ret,
            139,
            &[h, byte, iu, mask, align],
        );
        let f = self.s.m.extract(c, r, 0);
        let v = self.as_int(f);
        self.strides.insert(key, v);
        Ok(Some(v))
    }

    fn view_shift(&mut self, src: &Source) -> Result<Option<V>, Why> {
        let index = match src {
            Source::Built { .. } | Source::Constant(_) => return Ok(None),
            Source::Loaded { load, first } => {
                let key = (self.cur, *load, *first);
                if let Some(&v) = self.shifts.get(&key) {
                    return Ok(Some(v));
                }
                let index = self.heap_index(*load, *first, false)?;
                let v = self.listed_shift(src, index);
                self.shifts.insert(key, v);
                return Ok(Some(v));
            }
            Source::Phi { block, args } => self.descriptor_phi(*block, args, false, 8)?,
            Source::Select { scc, args } => self.select_index(*scc, args, false)?,
            Source::Fetched { .. } | Source::Lanes { .. } | Source::LanePhi { .. } => {
                self.lane_heap_index(src, false)?
            }
        };
        Ok(Some(self.listed_shift(src, index)))
    }

    fn listed_shift(&mut self, src: &Source, index: V) -> V {
        if !self.through_tables(src, false) {
            return self.shift_at(index);
        }
        let (in_heap, _, offset) = self.in_heap(index);
        let shift = self.shift_at(index);
        self.s.m.select(self.cur, in_heap, offset, shift)
    }

    fn shift_at(&mut self, index: V) -> V {
        let c = self.cur;
        let last = self.s.m.i32(super::shader::SLOT_STRIDES_COUNT - 1);
        let i32t = self.s.t.i32;
        let slot = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[index, last]);
        let two = self.s.m.i32(2);
        let byte = self.s.m.bin(c, Bin::Shl, slot, two);
        let h = self.s.root_srv_handle(super::shader::SLOT_SHIFTS);
        let iu = self.s.m.undef(self.s.t.i32);
        let mask = self.s.m.i8(1);
        let align = self.s.m.i32(4);
        let r = self.s.op(
            c,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            self.s.t.res_ret,
            139,
            &[h, byte, iu, mask, align],
        );
        let f = self.s.m.extract(c, r, 0);
        self.as_int(f)
    }

    fn shifted(&mut self, off: V, shift: V) -> V {
        let c = self.cur;
        let biased = self.s.m.bin(c, Bin::Add, off, shift);
        if super::exact::on(super::exact::Piece::Ints) {
            super::fired("EXACT-INT");
            return self.s.op(c, "binary.i32", Attr::ReadNone, self.s.t.i32, 39, &[off, biased]);
        }
        let wrapped = self.s.m.cmp(c, pred::IULT, biased, shift);
        self.s.m.select(c, wrapped, off, biased)
    }

    fn heap_index(&mut self, load: Site, first: u8, sampler: bool) -> Result<V, Why> {
        if let Some(word) = self.uniform_word(load, first, sampler) {
            return Ok(word);
        }
        let word = self.heap_index_here(load, first, sampler)?;
        #[cfg(test)]
        let word = self.unproven_word(load, word);
        Ok(word)
    }

    fn heap_slot(&mut self, root: RootType, addr: V, sampler: bool) -> V {
        let c = self.cur;
        let shift = self.s.m.i32(if sampler { 4 } else { 5 });
        let index = self.s.m.bin(c, Bin::LShr, addr, shift);
        if sampler {
            return index;
        }
        let i32t = self.s.t.i32;
        match root {
            RootType::Table => {
                let two = self.s.m.i32(2);
                let byte = self.s.m.bin(c, Bin::Shl, index, two);
                let h = self.s.root_srv_handle(super::shader::SLOT_TABLES);
                let iu = self.s.m.undef(i32t);
                let mask = self.s.m.i8(1);
                let align = self.s.m.i32(4);
                let r = self.s.op(
                    c,
                    "rawBufferLoad.f32",
                    Attr::ReadOnly,
                    self.s.t.res_ret,
                    139,
                    &[h, byte, iu, mask, align],
                );
                let f = self.s.m.extract(c, r, 0);
                self.as_int(f)
            }
            RootType::ResourceHeap => match super::shader::view_title_limit() {
                0 => index,
                limit => {
                    let end = self.s.m.i32(limit);
                    self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[index, end])
                }
            },
            _ => index,
        }
    }

    fn f64_to_f32_bits(&mut self, lo: V, hi: V) -> V {
        let c = self.cur;
        let k0 = self.s.m.i32(0);
        let k1 = self.s.m.i32(1);
        let sign_mask = self.s.m.i32(0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, hi, sign_mask);

        let k20 = self.s.m.i32(20);
        let k7ff = self.s.m.i32(0x7FF);
        let exp64 = self.s.m.bin(c, Bin::LShr, hi, k20);
        let exp64 = self.s.m.bin(c, Bin::And, exp64, k7ff);

        let frac_mask = self.s.m.i32(0x000F_FFFF);
        let frac_hi = self.s.m.bin(c, Bin::And, hi, frac_mask);
        let frac_any = self.s.m.bin(c, Bin::Or, frac_hi, lo);
        let frac_nz = self.s.m.cmp(c, pred::NE, frac_any, k0);

        let k3 = self.s.m.i32(3);
        let k29 = self.s.m.i32(29);
        let m23_hi = self.s.m.bin(c, Bin::Shl, frac_hi, k3);
        let m23_lo = self.s.m.bin(c, Bin::LShr, lo, k29);
        let m23 = self.s.m.bin(c, Bin::Or, m23_hi, m23_lo);

        let rem_mask = self.s.m.i32(0x1FFF_FFFF);
        let rem = self.s.m.bin(c, Bin::And, lo, rem_mask);
        let half_rem = self.s.m.i32(0x1000_0000);
        let gt_half = self.s.m.cmp(c, pred::IUGT, rem, half_rem);
        let eq_half = self.s.m.cmp(c, pred::EQ, rem, half_rem);
        let m23_odd_bit = self.s.m.bin(c, Bin::And, m23, k1);
        let m23_odd = self.s.m.cmp(c, pred::NE, m23_odd_bit, k0);
        let tie_up = self.s.m.bin(c, Bin::And, eq_half, m23_odd);
        let norm_round = self.s.m.bin(c, Bin::Or, gt_half, tie_up);
        let norm_inc = self.s.m.select(c, norm_round, k1, k0);

        let k896 = self.s.m.i32(896);
        let k23 = self.s.m.i32(23);
        let exp32 = self.s.m.bin(c, Bin::Sub, exp64, k896);
        let exp32_sh = self.s.m.bin(c, Bin::Shl, exp32, k23);
        let norm_body = self.s.m.bin(c, Bin::Add, exp32_sh, m23);
        let norm_body = self.s.m.bin(c, Bin::Add, norm_body, norm_inc);
        let norm_res = self.s.m.bin(c, Bin::Or, sign, norm_body);

        let k897 = self.s.m.i32(897);
        let k32 = self.s.m.i32(32);
        let k31 = self.s.m.i32(31);
        let imp = self.s.m.i32(0x0080_0000);
        let sig24 = self.s.m.bin(c, Bin::Or, imp, m23);
        let raw_shift = self.s.m.bin(c, Bin::Sub, k897, exp64);
        let lt1 = self.s.m.cmp(c, pred::IULT, raw_shift, k1);
        let shift = self.s.m.select(c, lt1, k1, raw_shift);
        let gt23 = self.s.m.cmp(c, pred::IUGT, shift, k23);
        let shift = self.s.m.select(c, gt23, k23, shift);
        let sub_m = self.s.m.bin(c, Bin::LShr, sig24, shift);
        let inv_shift = self.s.m.bin(c, Bin::Sub, k32, shift);
        let lost = self.s.m.bin(c, Bin::Shl, sig24, inv_shift);
        let round_bit = self.s.m.bin(c, Bin::LShr, lost, k31);
        let round_on = self.s.m.cmp(c, pred::NE, round_bit, k0);
        let low31 = self.s.m.i32(0x7FFF_FFFF);
        let lost_lo = self.s.m.bin(c, Bin::And, lost, low31);
        let sticky = self.s.m.bin(c, Bin::Or, lost_lo, rem);
        let sticky_on = self.s.m.cmp(c, pred::NE, sticky, k0);
        let sub_odd_bit = self.s.m.bin(c, Bin::And, sub_m, k1);
        let sub_odd = self.s.m.cmp(c, pred::NE, sub_odd_bit, k0);
        let sub_tie = self.s.m.bin(c, Bin::Or, sticky_on, sub_odd);
        let sub_round = self.s.m.bin(c, Bin::And, round_on, sub_tie);
        let sub_inc = self.s.m.select(c, sub_round, k1, k0);
        let sub_body = self.s.m.bin(c, Bin::Add, sub_m, sub_inc);
        let sub_res = self.s.m.bin(c, Bin::Or, sign, sub_body);

        let k873 = self.s.m.i32(873);
        let eq873 = self.s.m.cmp(c, pred::EQ, exp64, k873);
        let round_min = self.s.m.bin(c, Bin::And, eq873, frac_nz);
        let min_bit = self.s.m.select(c, round_min, k1, k0);
        let under_res = self.s.m.bin(c, Bin::Or, sign, min_bit);

        let is_exp_all = self.s.m.cmp(c, pred::EQ, exp64, k7ff);
        let is_nan = self.s.m.bin(c, Bin::And, is_exp_all, frac_nz);
        let inf_bits = self.s.m.i32(0x7F80_0000);
        let qnan_bits = self.s.m.i32(0x7FC0_0000);
        let nan_body = self.s.m.bin(c, Bin::Or, qnan_bits, m23);
        let over_body = self.s.m.select(c, is_nan, nan_body, inf_bits);
        let over_res = self.s.m.bin(c, Bin::Or, sign, over_body);

        let k874 = self.s.m.i32(874);
        let k1151 = self.s.m.i32(1151);
        let is_under = self.s.m.cmp(c, pred::IULT, exp64, k874);
        let is_sub = self.s.m.cmp(c, pred::IULT, exp64, k897);
        let is_over = self.s.m.cmp(c, pred::IUGE, exp64, k1151);
        let r = self.s.m.select(c, is_over, over_res, norm_res);
        let r = self.s.m.select(c, is_sub, sub_res, r);
        self.s.m.select(c, is_under, under_res, r)
    }

    fn per_vertex(&self, row: u8) -> bool {
        self.x.io.interps.iter().any(|(_, i)| match *i {
            Interp::Weighted { attribute } => attribute.row == row,
            Interp::Vertex { attribute, vertex } => {
                attribute.row == row && vertex != 2 && self.interpolated(row)
            }
            Interp::Interpolated { .. } => false,
        })
    }

    fn interp_rows(&self, site: Site, interp: &Interp) -> Vec<u8> {
        let (Interp::Interpolated { attribute, .. } | Interp::Vertex { attribute, .. } | Interp::Weighted { attribute }) =
            *interp;
        let StageIo::Ps { inputs, .. } = &self.x.native.io else {
            return vec![attribute.row];
        };
        let Some(input) = inputs.iter().find(|i| i.row == attribute.row && i.fp16) else {
            return vec![attribute.row];
        };
        let name = self.x.p.blocks[site.0].insts[site.1].name();
        let low = 2 * attribute.channel;
        let halves = if name.ends_with("_f16") {
            vec![low + u8::from(attribute.high)]
        } else {
            vec![low, low + 1]
        };
        let packs = if input.pack2 {
            input_packs(&self.x.native.io, &self.s.inputs)
        } else {
            Vec::new()
        };
        let mut rows: Vec<u8> = halves
            .into_iter()
            .filter_map(|h| {
                if input.pack2 {
                    packed_half(&self.s.inputs, &packs, attribute.row, h).map(|(row, _)| row)
                } else {
                    h.is_multiple_of(2).then_some(attribute.row)
                }
            })
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    fn vertex_rows(&mut self) -> &HashSet<u8> {
        if self.vertex_rows.is_none() {
            let mut reads = Vec::new();
            for (site, interp) in &self.x.io.interps {
                let rows = self.interp_rows(*site, interp);
                let (per_vertex, mode, interpolated) = match *interp {
                    Interp::Weighted { .. } => (true, 1, false),
                    Interp::Vertex { vertex: 2, .. } => (false, 1, false),
                    Interp::Vertex { attribute, .. } => (self.interpolated(attribute.row), 1, false),
                    Interp::Interpolated {
                        attribute,
                        barycentric,
                        ..
                    } => (self.per_vertex(attribute.row), interp_mode(barycentric).unwrap_or(0), true),
                };
                reads.push((rows, per_vertex, mode, interpolated));
            }
            let mut marked: HashSet<u8> = reads
                .iter()
                .filter(|r| r.1)
                .flat_map(|r| r.0.iter().copied())
                .collect();
            let before = marked.clone();
            let mut modes: HashMap<u8, u8> = HashMap::new();
            let integers = self.s.inputs.iter().filter(|e| super::out_rows::packs(e.kind) && e.comp != 9);
            for r in integers.filter_map(|e| u8::try_from(e.row?).ok()) {
                modes.insert(r, 1);
            }
            for (rows, _, mode, _) in &reads {
                for &r in rows {
                    if *modes.entry(r).or_insert(*mode) != *mode {
                        marked.insert(r);
                    }
                }
            }
            loop {
                let before = marked.len();
                for (rows, _, _, interpolated) in &reads {
                    if *interpolated && rows.iter().any(|r| marked.contains(r)) {
                        marked.extend(rows.iter().copied());
                    }
                }
                if marked.len() == before {
                    break;
                }
            }
            if !marked.is_subset(&before) {
                super::fired("OUT-2-IN");
            }
            self.vertex_rows = Some(marked);
        }
        self.vertex_rows.as_ref().expect("made above")
    }

    fn interpolated(&self, row: u8) -> bool {
        self.x.io.interps.iter().any(|(_, i)| match *i {
            Interp::Interpolated { attribute, .. } | Interp::Weighted { attribute } => {
                attribute.row == row
            }
            Interp::Vertex { .. } => false,
        })
    }

    fn eval_channel(&mut self, row: u8, ch: u8, eval: Eval) -> Result<V, Why> {
        let (id, col) = self
            .find_input(row, ch)
            .ok_or("an input the signature lacks")?;
        let mode = match eval {
            Eval::Mode(mode) => mode,
            Eval::Weights { .. } => 1,
        };
        let e = &mut self.s.inputs[id];
        if e.interp != mode && e.usage != 0 {
            return Err("one input interpolated two ways");
        }
        e.interp = mode;
        let Eval::Weights { p0, i, j } = eval else {
            return match self.load_any_input(id, col) {
                Val::I32(x) => Ok(x),
                _ => Err("an input"),
            };
        };
        let v0 = self.vertex_input(id, col, 0);
        let c = self.cur;
        let mut acc = p0.then_some(v0);
        for (k, w) in [(1, i), (2, j)] {
            let Some(w) = w else { continue };
            let vk = self.vertex_input(id, col, k);
            let d = self.s.m.bin(c, Bin::Sub, vk, v0);
            acc = Some(match acc {
                Some(a) => self.fmad(w, d, a),
                None => self.s.m.bin(c, Bin::Mul, w, d),
            });
        }
        let acc = acc.ok_or("an interpolation")?;
        Ok(self.as_int(acc))
    }

    fn vertex_input(&mut self, id: usize, col: u8, k: u8) -> V {
        let e = &mut self.s.inputs[id];
        e.usage |= 1 << col;
        let int = e.comp != 9;
        let (ty, suffix) = if int {
            (self.s.t.i32, ".i32")
        } else {
            (self.s.t.f32, ".f32")
        };
        self.s.flags |= flags::BARYCENTRICS;
        let entry = self.s.entry;
        let args = [
            self.s.m.i32(id as u32),
            self.s.m.i32(0),
            self.s.m.i8(col),
            self.s.m.i8(k),
        ];
        let v = self.s.op(
            entry,
            &format!("attributeAtVertex{suffix}"),
            Attr::ReadNone,
            ty,
            137,
            &args,
        );
        if int {
            self.s.m.cast(entry, Cast::Bitcast, v, self.s.t.f32)
        } else {
            v
        }
    }

    fn limit_at_branch(&self, b: usize, taken: usize, not_taken: usize) -> Option<(usize, usize)> {
        if !loop_exit() || taken == not_taken {
            return None;
        }
        let (p, st) = (self.x.p, self.x.st);
        let latch_of = |l: usize| match st.exits[l] {
            LaneExit::Jump(h) if self.counters.contains_key(&h) && self.rpo[h] <= self.rpo[l] => Some(h),
            _ => None,
        };
        let (latch, head, other) = match (latch_of(taken), latch_of(not_taken)) {
            (Some(h), None) => (taken, h, not_taken),
            (None, Some(h)) => (not_taken, h, taken),
            _ => return None,
        };
        let lowered = |q: usize| self.block[q].is_some();
        if !(lowered(latch) && lowered(other) && self.rpo[latch] > self.rpo[b] && self.rpo[other] > self.rpo[b]) {
            return None;
        }
        let ways = |q: usize| match st.exits[q] {
            LaneExit::Jump(t) => [Some(t), None],
            LaneExit::Branch { taken, not_taken, .. } => [Some(taken), Some(not_taken)],
            LaneExit::End | LaneExit::Indirect => [None, None],
        };
        let into_latch = |q: usize| q != b && lowered(q) && ways(q).contains(&Some(latch));
        if p.blocks[latch].preds.iter().any(|&q| q != b && lowered(q)) || (0..p.blocks.len()).any(into_latch) {
            return None;
        }
        let mut seen = vec![false; p.blocks.len()];
        let mut work = vec![other];
        while let Some(x) = work.pop() {
            if x == head || seen[x] || !lowered(x) {
                continue;
            }
            seen[x] = true;
            for to in ways(x).into_iter().flatten() {
                if to == head && self.rpo[head] <= self.rpo[x] {
                    return None;
                }
                work.push(to);
            }
        }
        Some((latch, head))
    }

    fn fill_round(
        &mut self,
        zeroed: &mut Vec<(Value, usize, Why)>,
        marked: &mut Option<usize>,
    ) -> Result<(), Stop> {
        let p = self.x.p;
        let st = self.x.st;
        while let Some((v, b, i)) = self.pending_masks.pop() {
            let phi = &p.blocks[b].phis[i];
            let offset = p.blocks[b].offset;
            let args = st
                .phi_masks
                .get(&phi.value)
                .ok_or_else(|| unsupported(offset, "a lane-mask join of an untracked mask"))?;
            let mut incoming = Vec::new();
            for (n, &q) in p.blocks[b].preds.iter().enumerate() {
                let Some(qb) = self.tail[q] else { continue };
                let qb = self.edges.get(&(q, b)).copied().unwrap_or(qb);
                let mut x = self.boolean(args[n], qb).map_err(|w| unsupported(offset, w))?;
                if matches!(phi.reg, Reg::S(c) if c == EXEC || c == EXEC + 1)
                    && let Some(k) = self.inner[q]
                    && !self.left[k].region[b]
                    && let Some(g) = self.gone(q).map_err(|w| unsupported(offset, w))?
                {
                    x = self.s.m.bin(qb, Bin::And, x, g.stays);
                }
                incoming.push((x, qb));
            }
            self.s.m.set_phi(v, incoming);
        }
        for (m, b, i) in std::mem::take(&mut self.made_phis) {
            let phi = &p.blocks[b].phis[i];
            let mut incoming = Vec::new();
            for (n, &q) in p.blocks[b].preds.iter().enumerate() {
                let Some(qb) = self.tail[q] else { continue };
                let qb = self.edges.get(&(q, b)).copied().unwrap_or(qb);
                let x = self.made.get(&phi.args[n]).copied().ok_or_else(|| {
                    unsupported(p.blocks[b].offset, "a join of values made of scalars without a number")
                })?;
                incoming.push((x, qb));
            }
            self.s.m.set_phi(m, incoming);
        }
        let live = self.live_edges();
        marked.get_or_insert(self.read_phis.len());
        for (v, b, i) in std::mem::take(&mut self.data_phis) {
            let phi = &p.blocks[b].phis[i];
            let bit = phi.reg == Reg::Scc;
            let st = self.x.st;
            let numbers = !bit
                && !st.masks.contains_key(&phi.value)
                && !st.highs.contains_key(&phi.value)
                && phi
                    .args
                    .iter()
                    .any(|a| matches!(self.vals.get(a), Some(Val::I32(_))));
            let mut incoming = Vec::new();
            for (n, &q) in p.blocks[b].preds.iter().enumerate() {
                let Some(qb) = self.tail[q] else { continue };
                let qb = self.edges.get(&(q, b)).copied().unwrap_or(qb);
                let arg = phi.args[n];
                let read = live.contains(&(phi.value, n));
                if read && !self.vals.contains_key(&arg) {
                    let _ = self.lazy_barycentric(arg);
                    if !self.vals.contains_key(&arg)
                        && let Some(&(param, dword)) = self.params.get(&arg)
                    {
                        let val = self.user(param, dword);
                        self.vals.insert(arg, val);
                    }
                }
                let x = match (self.vals.get(&arg).copied(), bit) {
                    (Some(Val::I32(x)), false) | (Some(Val::Bit(x)), true) => x,
                    (Some(Val::Missing(_)) | None, false)
                        if numbers && self.dead(arg, &mut Vec::new()) =>
                    {
                        self.s.m.i32(0)
                    }
                    (Some(Val::Missing(_)) | None, false)
                        if read
                            && self.mask_data == MaskData::Console
                            && (st.masks.contains_key(&arg) || st.highs.contains_key(&arg)) =>
                    {
                        match self.mask_dword(arg) {
                            Ok(x) => x,
                            Err(why) => return Err(Stop::Retry(phi.value, why)),
                        }
                    }
                    (Some(Val::Missing(_)) | None, true)
                        if read
                            && self.mask_data == MaskData::Console
                            && st.scc_some.contains_key(&arg) =>
                    {
                        let per_lane = !st.wide.contains(&q)
                            && matches!(st.exits[q], LaneExit::Branch { when, .. }
                                if !st.bools.support(when).iter().all(|a| matches!(a, Atom::Uniform(_))));
                        if per_lane {
                            for &other in p.blocks[b].preds.iter().filter(|&&o| o != q) {
                                need(other);
                            }
                            return Err(Stop::Retry(phi.value, LANE_MASK));
                        }
                        match self.scc_some(arg) {
                            Ok(x) => x,
                            Err(why) => return Err(Stop::Retry(phi.value, why)),
                        }
                    }
                    (Some(Val::Bit(_)), false) if read => {
                        return Err(Stop::Retry(phi.value, "an SCC joined with SGPR values"));
                    }
                    (Some(Val::Missing(why)), _) if read => {
                        return Err(Stop::Retry(phi.value, why));
                    }
                    _ if read => {
                        return Err(Stop::Retry(phi.value, "a join of mismatched values"));
                    }
                    (val, _) => {
                        zeroed.push((
                            phi.value,
                            n,
                            match (val, bit) {
                                (Some(Val::Missing(why)), _) => why,
                                (Some(Val::Bit(_)), false) => "an SCC joined with SGPR values",
                                _ => "a join of mismatched values",
                            },
                        ));
                        if bit {
                            self.s.m.bool(false)
                        } else {
                            self.s.m.i32(0)
                        }
                    }
                };
                incoming.push((x, qb));
            }
            self.s.m.set_phi(v, incoming);
        }
        for (v, b, i) in std::mem::take(&mut self.free_phis) {
            let phi = &p.blocks[b].phis[i];
            let mut incoming = Vec::new();
            for (n, &q) in p.blocks[b].preds.iter().enumerate() {
                let Some(qb) = self.tail[q] else { continue };
                let qb = self.edges.get(&(q, b)).copied().unwrap_or(qb);
                let Some(&x) = self.free.get(&phi.args[n]) else {
                    return Err(unsupported(p.blocks[b].offset, "a join of values made of scalars that did not lower"));
                };
                incoming.push((x, qb));
            }
            self.s.m.set_phi(v, incoming);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HalfDst {
    high: bool,
    keep: bool,
    sext: bool,
}

impl HalfDst {
    fn of(v: &Valu) -> Result<Self, Why> {
        let mut d = Self {
            high: v.opsel >> 3 & 1 != 0,
            keep: true,
            sext: false,
        };
        if let Some(sd) = v.sdwa {
            match (sd.dst_sel, sd.dst_unused) {
                (4, 2) => {}
                (5, 2) => d.high = true,
                (4, 1) => (d.keep, d.sext) = (false, true),
                (4 | 6, _) => d.keep = false,
                (5, _) => (d.high, d.keep) = (true, false),
                _ => return Err("an SDWA destination of a 16-bit operation"),
            }
        }
        Ok(d)
    }

    fn place<E: narrow16::Ops>(self, e: &mut E, x: E::V, old: E::V) -> E::V {
        let k16 = e.k(16);
        if self.sext {
            let t = e.bin(Bin::Shl, x, k16);
            return e.bin(Bin::AShr, t, k16);
        }
        let low = e.k(0xFFFF);
        let x = e.bin(Bin::And, x, low);
        if self.high {
            let o = e.bin(Bin::And, old, low);
            let x = e.bin(Bin::Shl, x, k16);
            e.bin(Bin::Or, o, x)
        } else {
            let keep = e.k(0xFFFF_0000);
            let o = e.bin(Bin::And, old, keep);
            e.bin(Bin::Or, o, x)
        }
    }
}
