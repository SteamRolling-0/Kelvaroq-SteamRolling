// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};

use super::super::{Wave, Why};
use crate::emit::by_hash;
use crate::emit::wave::{Op, Section, Shape, sections};
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{EXEC, Inst, Program, Reg, Value};
use crate::structure::{Atom, Bool, LaneExit, Structured};

pub(super) const SOME_PATHS_ONLY: Why = "a value that depends on the wave on some paths only";
const FIRST_LANE_AS_DATA: Why = "a wave's first-lane number used as data";
const TOTAL_AS_DATA: Why = "a count or sum over the wave used as data";
const PREFIX_WITHOUT_BASE: Why = "a count or sum over the lanes below used without a reserved base";
const FIRST_LANE_WRITE: Why = "a write by the wave's first lane other than its reservation";

#[derive(Clone, Default)]
pub(super) struct Classes {
    table: HashMap<Value, Wave>,
    first_lane_tests: HashSet<Value>,
}

impl Classes {
    pub(super) fn same_as(&self, earlier: &Classes) -> bool {
        self.table == earlier.table && self.first_lane_tests.len() == earlier.first_lane_tests.len()
    }

    fn class_of(&self, v: Value) -> Wave {
        self.table.get(&v).copied().unwrap_or(Wave::Plain)
    }

    fn class_of_any(&self, v: Option<Value>) -> Wave {
        v.map_or(Wave::Plain, |v| self.class_of(v))
    }

    fn set(&mut self, v: Value, class: Wave) {
        if class == Wave::Plain {
            self.table.remove(&v);
        } else {
            self.table.insert(v, class);
        }
    }
}

pub(super) struct Survey<'p> {
    p: &'p Program,
    st: &'p Structured,
    sections: Vec<HashMap<usize, Section>>,
    order: Vec<usize>,
    group_counter: bool,
}

impl<'p> Survey<'p> {
    pub(super) fn new(p: &'p Program, st: &'p Structured) -> Self {
        Survey {
            p,
            st,
            sections: (0..p.blocks.len()).map(|b| sections(p, b)).collect(),
            order: crate::ir::reverse_postorder(&p.blocks),
            group_counter: by_hash::current_lowering().own_barriers.is_some(),
        }
    }

    pub(super) fn sweep(&self, classes: &mut Classes, check: bool) -> Result<(), (usize, Why)> {
        let mut guarded: HashMap<Value, (usize, Bool)> = HashMap::new();
        for &b in &self.order {
            let block = &self.p.blocks[b];
            for phi in &block.phis {
                let class = phi
                    .args
                    .iter()
                    .map(|&a| classes.class_of(a))
                    .reduce(join_classes)
                    .unwrap_or(Wave::Plain);
                classes.set(phi.value, class);
            }
            for (i, inst) in block.insts.iter().enumerate() {
                if let Some(section) = self.section_around(b, i) {
                    for &(_, v) in &inst.writes {
                        let class = self.step_class(classes, section.shapes.get(&v).copied());
                        classes.set(v, class);
                    }
                    continue;
                }
                let name = inst.name();
                if name.starts_with("s_cbranch") {
                    continue;
                }
                let guard = self.st.guards[b][i];
                let lifted: Vec<Value> = match guard {
                    Some(g) => inst
                        .reads
                        .iter()
                        .map(|&(_, v)| v)
                        .filter(|v| {
                            guarded.get(v) == Some(&(b, g)) && classes.class_of(*v) == Wave::Mixed
                        })
                        .collect(),
                    None => Vec::new(),
                };
                for v in &lifted {
                    classes.table.remove(v);
                }
                let outcome = self.classify_instruction(classes, inst);
                for &v in &lifted {
                    classes.table.insert(v, Wave::Mixed);
                }
                let offset = inst.machine.offset;
                let (class, reserves) = match outcome {
                    Ok(found) => found,
                    Err(why) if check => return Err((offset, why)),
                    Err(_) => (Wave::Mixed, false),
                };
                if check
                    && writes_memory(inst)
                    && !reserves
                    && self.first_lane_mask(classes, inst.read(Reg::S(EXEC)))
                {
                    return Err((offset, FIRST_LANE_WRITE));
                }
                for &(reg, v) in &inst.writes {
                    let mut written = class;
                    if reg == Reg::Scc && !name.starts_with("s_bcnt1") {
                        written = if wild(class) {
                            Wave::Mixed
                        } else {
                            Wave::Plain
                        };
                    }
                    if let Some(g) = guard
                        && matches!(reg, Reg::V(_))
                        && written == Wave::Plain
                    {
                        let old = inst.read(reg);
                        let kept = classes.class_of_any(old);
                        let from_wave = matches!(kept, Wave::First | Wave::Total(_) | Wave::Prefix)
                            || (kept == Wave::Mixed
                                && old.is_some_and(|a| guarded.contains_key(&a)));
                        if from_wave {
                            written = Wave::Mixed;
                            guarded.insert(v, (b, g));
                        }
                    }
                    classes.set(v, written);
                }
            }
            if check {
                self.check_exit(classes, b)?;
            }
        }
        Ok(())
    }

    fn section_around(&self, b: usize, i: usize) -> Option<&Section> {
        self.sections[b]
            .iter()
            .find(|&(&open, section)| open < i && i < section.end)
            .map(|(_, section)| section)
    }

    fn step_class(&self, classes: &Classes, shape: Option<Shape>) -> Wave {
        let Some(shape) = shape else {
            return Wave::Mixed;
        };
        match shape {
            Shape::K(_) => Wave::Plain,
            Shape::Value(x) | Shape::Masked(x, _, _) => classes.class_of(x),
            Shape::Active(op, src, mask, _) => match classes.class_of(src) {
                Wave::Plain | Wave::Base => Wave::Total(op),
                Wave::Total(inner) if inner == op && self.first_lane_mask(classes, Some(mask)) => {
                    Wave::Total(op)
                }
                _ => Wave::Mixed,
            },
            Shape::Prefix(Op::AddU, src, mask, _, _) => match classes.class_of(src) {
                Wave::Plain | Wave::Base => Wave::Prefix,
                Wave::Total(Op::AddU) if self.first_lane_mask(classes, Some(mask)) => Wave::Prefix,
                _ => Wave::Mixed,
            },
            Shape::Prefix(..) | Shape::ActiveF64(..) => Wave::Mixed,
        }
    }

    fn classify_instruction(
        &self,
        classes: &mut Classes,
        inst: &Inst,
    ) -> Result<(Wave, bool), Why> {
        use Wave::{Base, First, Plain, Prefix, Total};
        let (listed, read_back) = named_operands(inst, self.group_counter);
        let named: Vec<Operand> = listed.iter().copied().chain(read_back).collect();
        let values: Vec<Option<Value>> = named
            .iter()
            .map(|op| register_of(op).and_then(|reg| inst.read(reg)))
            .collect();
        let kinds: Vec<Wave> = values.iter().map(|&v| classes.class_of_any(v)).collect();
        for &(reg, v) in &inst.reads {
            let exec = reg == Reg::S(EXEC) || reg == Reg::S(EXEC + 1);
            let old_content = matches!(reg, Reg::V(_)) && inst.writes.iter().any(|w| w.0 == reg);
            if exec || old_content || values.contains(&Some(v)) {
                continue;
            }
            let class = classes.class_of(v);
            if wild(class) {
                return Err(reason(class));
            }
        }
        let name = inst.name();
        let first_is_mask = self.is_mask_dword(values.first().copied().flatten());
        match (name, kinds.as_slice()) {
            ("s_ff1_i32_b64" | "s_ff1_i32_b32", _) if first_is_mask => return Ok((First, false)),
            ("s_bcnt1_i32_b64" | "s_bcnt1_i32_b32", _) if first_is_mask => {
                return Ok((Total(Op::AddU), false));
            }
            ("v_mbcnt_lo_u32_b32" | "v_mbcnt_hi_u32_b32", &[_, added]) => {
                let settled = matches!(added, Plain | Base);
                let scalar_mask = matches!(named[0], Operand::Scalar { .. });
                return if (scalar_mask && settled) || added == Prefix {
                    Ok((Prefix, false))
                } else if settled {
                    Ok((Plain, false))
                } else {
                    Err(reason(added))
                };
            }
            _ => {}
        }
        let Some(first_wild) = kinds.iter().copied().find(|&k| wild(k)) else {
            let reserved = matches!(inst.fields, Fields::Valu(_) | Fields::Sop { .. })
                && kinds.contains(&Base);
            return Ok((if reserved { Base } else { Plain }, false));
        };
        let refusal = reason(first_wild);
        let counts = |k: Wave| k == Total(Op::AddU);
        let scales = |k: Wave| counts(k) || k == Prefix;
        let class = match (name, kinds.as_slice()) {
            ("v_mov_b32" | "s_mov_b32", &[k]) => k,
            ("v_cmp_eq_i32" | "v_cmp_eq_u32" | "v_cmpx_eq_i32" | "v_cmpx_eq_u32", &[a, b]) => {
                let lane = if a == First && !wild(b) {
                    1
                } else if b == First && !wild(a) {
                    0
                } else {
                    return Err(refusal);
                };
                if !matches!(named[lane], Operand::Vector { .. }) {
                    return Err(reason(First));
                }
                if let Some(mask) = compare_mask(inst, name) {
                    classes.first_lane_tests.insert(mask);
                }
                Plain
            }
            ("v_add_nc_u32" | "s_add_i32", &[a, b]) => match (a, b) {
                (Prefix, Base) | (Base, Prefix) => Base,
                (Prefix, Plain) | (Prefix, Prefix) | (Plain, Prefix) => Prefix,
                _ if counts(a) && counts(b) => a,
                _ => return Err(refusal),
            },
            ("v_sub_nc_u32" | "s_sub_i32", &[a, b]) => match (a, b) {
                (Base, Prefix) => Base,
                (Prefix, Plain) => Prefix,
                (Plain, y) if counts(y) && named[0] == Operand::Const(128) => y,
                _ => return Err(refusal),
            },
            ("s_mul_i32" | "v_mul_lo_u32" | "v_mul_u32_u24", &[a, b]) => {
                if b == Plain && scales(a) {
                    a
                } else if a == Plain && scales(b) {
                    b
                } else {
                    return Err(refusal);
                }
            }
            ("s_lshl_b32", &[x, Plain]) | ("v_lshlrev_b32", &[Plain, x]) if scales(x) => x,
            ("v_lshl_add_u32", &[Prefix, Plain, c])
            | ("v_mad_u32_u24", &[Prefix, Plain, c] | &[Plain, Prefix, c])
                if !wild(c) =>
            {
                if c == Base {
                    Base
                } else {
                    Prefix
                }
            }
            ("ds_add_rtn_u32", &[Total(Op::AddU)]) if self.group_counter => {
                return self.reservation(classes, inst, true);
            }
            (_, &[Total(op)]) if name.contains("_atomic_") => {
                let expected = reserves_total(name, op);
                return self.reservation(classes, inst, expected);
            }
            _ => return Err(refusal),
        };
        Ok((class, false))
    }

    fn reservation(
        &self,
        classes: &Classes,
        inst: &Inst,
        expected: bool,
    ) -> Result<(Wave, bool), Why> {
        if expected && self.first_lane_mask(classes, inst.read(Reg::S(EXEC))) {
            Ok((Wave::Base, true))
        } else {
            Err(TOTAL_AS_DATA)
        }
    }

    fn check_exit(&self, classes: &Classes, b: usize) -> Result<(), (usize, Why)> {
        let Some(last) = self.p.blocks[b].insts.last() else {
            return Ok(());
        };
        if !last.name().starts_with("s_cbranch_scc") {
            return Ok(());
        }
        let Some(scc) = last.read(Reg::Scc) else {
            return Ok(());
        };
        if !wild(classes.class_of(scc)) {
            return Ok(());
        }
        let per_lane = matches!(
            self.st.exits[b],
            LaneExit::Branch { when, .. } if !self.st.bools.support(when).contains(&Atom::Uniform(scc))
        );
        if per_lane {
            Ok(())
        } else {
            Err((last.machine.offset, TOTAL_AS_DATA))
        }
    }

    fn first_lane_mask(&self, classes: &Classes, m: Option<Value>) -> bool {
        let Some(&lanes) = m.and_then(|m| self.st.masks.get(&m)) else {
            return false;
        };
        self.st
            .bools
            .support(lanes)
            .iter()
            .any(|atom| matches!(atom, Atom::Lane(v) if classes.first_lane_tests.contains(v)))
    }

    fn is_mask_dword(&self, v: Option<Value>) -> bool {
        v.is_some_and(|v| self.st.masks.contains_key(&v) || self.st.highs.contains_key(&v))
    }
}

fn wild(class: Wave) -> bool {
    !matches!(class, Wave::Plain | Wave::Base)
}

fn reason(class: Wave) -> Why {
    match class {
        Wave::First => FIRST_LANE_AS_DATA,
        Wave::Total(_) => TOTAL_AS_DATA,
        Wave::Prefix => PREFIX_WITHOUT_BASE,
        _ => SOME_PATHS_ONLY,
    }
}

fn join_classes(a: Wave, b: Wave) -> Wave {
    match (a, b) {
        _ if a == b => a,
        (Wave::Plain, kept @ (Wave::Base | Wave::Prefix))
        | (kept @ (Wave::Base | Wave::Prefix), Wave::Plain) => kept,
        _ => Wave::Mixed,
    }
}

fn named_operands(inst: &Inst, group_counter: bool) -> (&[Operand], Option<Operand>) {
    let name = inst.name();
    match &inst.fields {
        Fields::Valu(v) => (v.src.as_slice(), None),
        Fields::Sop { dst, src, .. } => {
            let read_back = matches!(name, "s_addk_i32" | "s_mulk_i32");
            (src.as_slice(), if read_back { *dst } else { None })
        }
        Fields::Buffer { data, .. } if name.contains("_atomic_") || name.contains("_store_") => {
            (data.as_slice(), None)
        }
        Fields::Ds { data, .. } if group_counter && name == "ds_add_rtn_u32" => {
            (data.as_slice(), None)
        }
        _ => (&[], None),
    }
}

fn register_of(op: &Operand) -> Option<Reg> {
    match *op {
        Operand::Vector { reg, .. } => Some(Reg::V(reg)),
        Operand::Scalar { code, .. } => (code != NULL).then_some(Reg::S(code)),
        _ => None,
    }
}

fn compare_mask(inst: &Inst, name: &str) -> Option<Value> {
    if name.starts_with("v_cmpx") {
        return inst.write(Reg::S(EXEC));
    }
    match &inst.fields {
        Fields::Valu(v) => match v.dst {
            Some(Operand::Scalar { code, .. }) => inst.write(Reg::S(code)),
            _ => None,
        },
        _ => None,
    }
}

fn writes_memory(inst: &Inst) -> bool {
    let name = inst.name();
    if name.contains("store") || name.contains("atomic") {
        return true;
    }
    match inst.fields {
        Fields::Exp { .. } => true,
        Fields::Flat { .. } => !name.starts_with("global_load_"),
        Fields::Ds { .. } => {
            let reads_only = ["ds_read", "ds_swizzle"]
                .iter()
                .any(|start| name.starts_with(start));
            !reads_only && !name.contains("permute")
        }
        _ => false,
    }
}

fn reserves_total(name: &str, op: Op) -> bool {
    let operation = match op {
        Op::AddU => "add",
        Op::MinU | Op::MinI => "min",
        Op::MaxU | Op::MaxI => "max",
        Op::Or => "or",
        Op::And => "and",
        Op::Xor => "xor",
        Op::AddF | Op::AddH | Op::MinF | Op::MaxF => return false,
    };
    let sign = match op {
        Op::MinU | Op::MaxU => "u",
        Op::MinI | Op::MaxI => "s",
        _ => "",
    };
    let rest = name.strip_prefix("buffer_atomic_");
    rest.and_then(|rest| rest.strip_prefix(sign)) == Some(operation)
}
