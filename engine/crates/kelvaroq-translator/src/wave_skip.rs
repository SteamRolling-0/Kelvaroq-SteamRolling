// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;

use crate::gfx10::{Fields, Operand};
use crate::ir::{Block, EXEC, Exit, Inst, M0, Program, Reg, VCC, Value};
use crate::native::HwStage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Off,
    Auto,
    On,
}

impl Mode {
    pub fn parse(value: Option<&str>) -> Mode {
        match value.map(str::trim) {
            Some("auto") => Mode::Auto,
            Some("1") => Mode::On,
            _ => Mode::Off,
        }
    }

    pub fn takes(self, stage: HwStage) -> bool {
        match self {
            Mode::Off => false,
            Mode::Auto => matches!(stage, HwStage::Vs | HwStage::Ms | HwStage::Cs),
            Mode::On => matches!(stage, HwStage::Vs | HwStage::Ms | HwStage::Cs | HwStage::Ps),
        }
    }
}

thread_local! {
    static FORCED: std::cell::Cell<Option<Mode>> = const { std::cell::Cell::new(None) };
}

pub fn with_mode<R>(m: Mode, f: impl FnOnce() -> R) -> R {
    let was = FORCED.replace(Some(m));
    let r = f();
    FORCED.set(was);
    r
}

pub fn mode() -> Mode {
    if let Some(m) = FORCED.get() {
        return m;
    }
    static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| Mode::parse(std::env::var("KELVAROQ_EXECZ_WAVE_SKIP").ok().as_deref()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    pub block: usize,
    pub region: usize,
    pub join: usize,
    pub scalars: Vec<usize>,
    pub loads: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Refusal {
    Kind,
    NoLoad,
    NoSave,
    NoRestore,
    Order,
    Escapes,
}

impl Refusal {
    pub fn name(self) -> &'static str {
        match self {
            Refusal::Kind => "kind",
            Refusal::NoLoad => "no-load",
            Refusal::NoSave => "no-save",
            Refusal::NoRestore => "no-restore",
            Refusal::Order => "order",
            Refusal::Escapes => "escapes",
        }
    }
}

pub fn census(p: &Program) -> (Vec<Skip>, Vec<(usize, Refusal)>) {
    let live = live_values(p);
    let mut taken = Vec::new();
    let mut refused = Vec::new();
    for b in 0..p.blocks.len() {
        let Some((region, join)) = outline(p, b) else { continue };
        match check(p, b, region, join, &live) {
            Ok(skip) => taken.push(skip),
            Err(why) => refused.push((b, why)),
        }
    }
    (taken, refused)
}

pub fn find(p: &Program) -> Vec<Skip> {
    census(p).0
}

pub fn hoisted(p: &Program, skips: &[Skip]) -> Program {
    let mut q = p.clone();
    for s in skips {
        let moved: Vec<Inst> = s.scalars.iter().map(|&i| p.blocks[s.region].insts[i].clone()).collect();
        let kept: Vec<Inst> = p.blocks[s.region]
            .insts
            .iter()
            .enumerate()
            .filter(|(i, _)| !s.scalars.contains(i))
            .map(|(_, inst)| inst.clone())
            .collect();
        q.blocks[s.region].insts = kept;
        let block = &mut q.blocks[s.block].insts;
        let branch = block.pop().expect("a branch block ends in its branch");
        block.extend(moved);
        block.push(branch);
    }
    q
}

pub fn applied(p: Program, stage: HwStage) -> Program {
    if !mode().takes(stage) {
        return p;
    }
    let skips = find(&p);
    if skips.is_empty() { p } else { hoisted(&p, &skips) }
}

pub fn moved(block: &Block, i: usize) -> bool {
    let Some(last) = block.insts.last() else { return false };
    last.name() == "s_cbranch_execz"
        && i + 1 < block.insts.len()
        && block.insts[i].machine.offset > last.machine.offset
}

fn outline(p: &Program, b: usize) -> Option<(usize, usize)> {
    let Exit::Branch { taken, not_taken } = p.blocks[b].exit else { return None };
    if p.blocks[b].insts.last()?.name() != "s_cbranch_execz" {
        return None;
    }
    let (region, join) = (not_taken, taken);
    let r = &p.blocks[region];
    let single = region != join && region != b && join != b && r.preds == [b] && r.phis.is_empty();
    (single && r.exit == Exit::Jump(join)).then_some((region, join))
}

fn check(p: &Program, b: usize, region: usize, join: usize, live: &HashSet<Value>) -> Result<Skip, Refusal> {
    let insts = &p.blocks[region].insts;
    let mut scalars = Vec::new();
    let mut loads = 0;
    let mut vector: HashSet<Value> = HashSet::new();
    let mut order = false;
    for (i, inst) in insts.iter().enumerate() {
        match kind(inst) {
            Some(Kind::Vector) => vector.extend(inst.writes.iter().map(|w| w.1)),
            Some(k) => {
                order |= inst.reads.iter().any(|r| vector.contains(&r.1));
                scalars.push(i);
                loads += usize::from(k == Kind::Load);
            }
            None => return Err(Refusal::Kind),
        }
    }
    if loads == 0 {
        return Err(Refusal::NoLoad);
    }
    if order {
        return Err(Refusal::Order);
    }
    let saved = saved_exec(p, b).ok_or(Refusal::NoSave)?;
    if !restores(p, join, &saved) {
        return Err(Refusal::NoRestore);
    }
    let written: HashSet<Value> = scalars
        .iter()
        .flat_map(|&i| insts[i].writes.iter().map(|w| w.1))
        .collect();
    let from_region = p.blocks[join].preds.iter().position(|&q| q == region).expect("the region goes to the target");
    let escapes = p.blocks[join]
        .phis
        .iter()
        .any(|phi| written.contains(&phi.args[from_region]) && live.contains(&phi.value));
    if escapes {
        return Err(Refusal::Escapes);
    }
    Ok(Skip { block: b, region, join, scalars, loads })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Load,
    Scalar,
    Vector,
}

const SCALAR_OPS: &[&str] = &[
    "s_mov_b32",
    "s_mov_b64",
    "s_movk_i32",
    "s_cmov_b32",
    "s_cmovk_i32",
    "s_cselect_b32",
    "s_add_u32",
    "s_add_i32",
    "s_addc_u32",
    "s_sub_u32",
    "s_sub_i32",
    "s_subb_u32",
    "s_addk_i32",
    "s_mul_i32",
    "s_mulk_i32",
    "s_mul_hi_u32",
    "s_mul_hi_i32",
    "s_lshl_b32",
    "s_lshl_b64",
    "s_lshr_b32",
    "s_lshr_b64",
    "s_ashr_i32",
    "s_lshl1_add_u32",
    "s_lshl2_add_u32",
    "s_lshl3_add_u32",
    "s_lshl4_add_u32",
    "s_and_b32",
    "s_or_b32",
    "s_xor_b32",
    "s_andn2_b32",
    "s_orn2_b32",
    "s_nand_b32",
    "s_nor_b32",
    "s_xnor_b32",
    "s_not_b32",
    "s_bfe_u32",
    "s_bfe_i32",
    "s_bfm_b32",
    "s_min_u32",
    "s_min_i32",
    "s_max_u32",
    "s_max_i32",
    "s_abs_i32",
    "s_absdiff_i32",
    "s_sext_i32_i8",
    "s_sext_i32_i16",
    "s_pack_ll_b32_b16",
    "s_pack_lh_b32_b16",
    "s_pack_hh_b32_b16",
    "s_cmp_eq_u32",
    "s_cmp_lg_u32",
    "s_cmp_gt_u32",
    "s_cmp_ge_u32",
    "s_cmp_lt_u32",
    "s_cmp_le_u32",
    "s_cmp_eq_i32",
    "s_cmp_lg_i32",
    "s_cmp_gt_i32",
    "s_cmp_ge_i32",
    "s_cmp_lt_i32",
    "s_cmp_le_i32",
];

fn lane_op(name: &str) -> bool {
    ["v_readlane", "v_readfirstlane", "v_writelane", "v_permlane", "v_mbcnt", "v_movrel", "v_swaprel", "v_interp"]
        .iter()
        .any(|p| name.starts_with(p))
}

fn kind(inst: &Inst) -> Option<Kind> {
    let name = inst.name();
    let masks = |r: &(Reg, Value)| matches!(r.0, Reg::S(c) if c == EXEC || c == EXEC + 1 || c == VCC || c == VCC + 1);
    match &inst.fields {
        Fields::Smem { .. } => {
            let load = name.starts_with("s_load_dword") || name.starts_with("s_buffer_load_dword");
            let clean = !inst.reads.iter().chain(&inst.writes).any(masks);
            (load && clean).then_some(Kind::Load)
        }
        Fields::Sop { dst, src, .. } => {
            let listed = SCALAR_OPS.contains(&name);
            let special = src.iter().chain(dst.iter()).any(|o| matches!(o, Operand::Const(251..=254)));
            let clean = !inst.reads.iter().chain(&inst.writes).any(masks) && inst.write(Reg::S(M0)).is_none();
            (listed && !special && clean).then_some(Kind::Scalar)
        }
        Fields::Valu(v) => {
            let plain = v.dpp.is_none() && !lane_op(name);
            let special = v.src.iter().any(|o| matches!(o, Operand::Const(251..=254)));
            let exec = inst.writes.iter().any(|w| matches!(w.0, Reg::S(c) if c == EXEC || c == EXEC + 1));
            (plain && !special && !exec).then_some(Kind::Vector)
        }
        _ => None,
    }
}

fn saved_exec(p: &Program, b: usize) -> Option<Vec<Value>> {
    let insts = &p.blocks[b].insts;
    let branch = insts.last()?;
    let halves: &[u8] = if p.wave64 { &[EXEC, EXEC + 1] } else { &[EXEC] };
    let set = insts.iter().rev().skip(1).find(|i| i.write(Reg::S(EXEC)).is_some())?;
    if halves.iter().any(|&h| set.write(Reg::S(h)).is_none() || set.write(Reg::S(h)) != branch.read(Reg::S(h))) {
        return None;
    }
    let sgprs = |i: &Inst| -> Vec<Value> {
        i.writes.iter().filter(|w| matches!(w.0, Reg::S(c) if c != EXEC && c != EXEC + 1)).map(|w| w.1).collect()
    };
    let saved = if set.name().starts_with("s_and_saveexec_b") {
        sgprs(set)
    } else if set.name().starts_with("v_cmpx_") {
        let copy = insts.iter().find(|i| {
            matches!(i.name(), "s_mov_b32" | "s_mov_b64")
                && halves.iter().all(|&h| i.read(Reg::S(h)).is_some() && i.read(Reg::S(h)) == set.read(Reg::S(h)))
        })?;
        sgprs(copy)
    } else {
        return None;
    };
    (saved.len() == halves.len()).then_some(saved)
}

fn restores(p: &Program, join: usize, saved: &[Value]) -> bool {
    let first = p.blocks[join]
        .insts
        .iter()
        .find(|i| i.read(Reg::S(EXEC)).is_some() || i.write(Reg::S(EXEC)).is_some());
    let Some(first) = first else { return false };
    let name = first.name();
    let restore = matches!(name, "s_or_b32" | "s_or_b64" | "s_mov_b32" | "s_mov_b64");
    let reads_saved = saved.iter().all(|&v| first.reads.iter().any(|r| r.1 == v));
    restore && first.write(Reg::S(EXEC)).is_some() && reads_saved
}

fn live_values(p: &Program) -> HashSet<Value> {
    let mut live: HashSet<Value> = p
        .blocks
        .iter()
        .flat_map(|b| b.insts.iter().flat_map(|i| i.reads.iter().map(|r| r.1)))
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for block in &p.blocks {
            for phi in &block.phis {
                if live.contains(&phi.value) {
                    for &a in &phi.args {
                        changed |= live.insert(a);
                    }
                }
            }
        }
    }
    live
}
