// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod route;
mod simulation;
mod symbol;

use std::collections::HashMap;

use crate::gfx10::{Fields, Operand};
use crate::ir::{EXEC, Inst, Program, Reg, Value};
use crate::resource::inline;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    AddU,
    AddF,
    AddH,
    MinU,
    MaxU,
    MinI,
    MaxI,
    MinF,
    MaxF,
    Or,
    And,
    Xor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    K(u32),
    Value(Value),
    Masked(Value, Value, u32),
    Active(Op, Value, Value, u32),
    ActiveF64(Value, Value, Value, bool),
    Prefix(Op, Value, Value, u32, bool),
}

pub(crate) struct Section {
    pub end: usize,
    pub shapes: HashMap<Value, Shape>,
}

pub(crate) fn sections(p: &Program, block: usize) -> HashMap<usize, Section> {
    let insts = &p.blocks[block].insts;
    let mut found = HashMap::new();
    let mut at = 0;
    while at < insts.len() {
        let Some((code, saved)) = find_opening(&insts[at]) else {
            at += 1;
            continue;
        };
        let Some(end) = find_closing(&insts[at + 1..], code, saved).map(|n| at + 1 + n) else {
            break;
        };
        let shapes = simulation::simulate(p.wave64, &insts[at + 1..end], saved);
        found.insert(at, Section { end, shapes });
        at = end + 1;
    }
    found
}

fn find_opening(inst: &Inst) -> Option<(u8, Value)> {
    let Fields::Sop {
        dst: Some(Operand::Scalar { code, .. }),
        src,
        ..
    } = &inst.fields
    else {
        return None;
    };
    let Some(&Operand::Const(constant)) = src.first() else {
        return None;
    };
    let turns_all_on = match inline(constant)? {
        u32::MAX => matches!(inst.name(), "s_or_saveexec_b32" | "s_or_saveexec_b64"),
        0 => matches!(inst.name(), "s_nand_saveexec_b32" | "s_nand_saveexec_b64"),
        _ => false,
    };
    if !turns_all_on {
        return None;
    }
    Some((*code, inst.write(Reg::S(*code))?))
}

fn find_closing(rest: &[Inst], code: u8, saved: Value) -> Option<usize> {
    rest.iter().position(|inst| {
        inst.write(Reg::S(EXEC)).is_some() && inst.read(Reg::S(code)) == Some(saved)
    })
}

impl Op {
    fn from_mnemonic(name: &str) -> Option<Op> {
        let (stem, ty) = name.strip_prefix("v_")?.rsplit_once('_')?;
        let numeric = |unsigned: Option<Op>, signed: Option<Op>, float: Option<Op>| match ty {
            "u32" => unsigned,
            "i32" => signed,
            "f32" => float,
            _ => None,
        };
        let bitwise = |op: Op| (ty == "b32").then_some(op);
        match stem {
            "add_nc" | "add_co" => numeric(Some(Op::AddU), None, None),
            "add" if ty == "f16" => Some(Op::AddH),
            "add" => numeric(None, None, Some(Op::AddF)),
            "min" => numeric(Some(Op::MinU), Some(Op::MinI), Some(Op::MinF)),
            "max" => numeric(Some(Op::MaxU), Some(Op::MaxI), Some(Op::MaxF)),
            "and" => bitwise(Op::And),
            "or" => bitwise(Op::Or),
            "xor" => bitwise(Op::Xor),
            _ => None,
        }
    }

    fn has_identity(self, k: u32) -> bool {
        match self {
            Op::AddU | Op::AddH | Op::MaxU | Op::Or | Op::Xor => k == 0,
            Op::AddF => k == 0 || k == (-0.0f32).to_bits(),
            Op::MinU | Op::And => k == u32::MAX,
            Op::MinI => k == i32::MAX as u32,
            Op::MaxI => k == i32::MIN as u32,
            Op::MinF => k == f32::INFINITY.to_bits(),
            Op::MaxF => k == f32::NEG_INFINITY.to_bits(),
        }
    }

    fn counts_duplicates(self) -> bool {
        matches!(self, Op::AddU | Op::AddF | Op::AddH | Op::Xor)
    }
}

fn buddies(a: u64, b: u64) -> bool {
    let (lower, upper) = if a.trailing_zeros() < b.trailing_zeros() {
        (a, b)
    } else {
        (b, a)
    };
    let n = lower.count_ones();
    if !n.is_power_of_two() || n >= 64 {
        return false;
    }
    let start = lower.trailing_zeros();
    start % (2 * n) == 0 && lower == ((1u64 << n) - 1) << start && upper == lower << n
}

#[cfg(test)]
mod contract_tests;
