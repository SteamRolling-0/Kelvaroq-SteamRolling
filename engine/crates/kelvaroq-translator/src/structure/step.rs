// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Atom, Bool, EXEC, Exit, Fields, Inst, Key, Lanes, NULL, Operand, Reg, VCC, Value};
use crate::gfx10::Valu;

#[derive(Clone, Copy)]
pub(super) struct Made {
    pub(super) dest: Option<(Key, Bool)>,
    pub(super) exec: Option<(Key, Bool)>,
    pub(super) derived: bool,
    pub(super) scc: Option<Bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Plain,
    Save,
    Write,
}

fn mask_compare(name: &str, wave64: bool) -> Option<bool> {
    let width = if wave64 { "64" } else { "32" };
    match name.strip_prefix("s_cmp_")?.strip_suffix(width)? {
        "eq_u" => Some(true),
        "lg_u" => Some(false),
        _ => None,
    }
}

impl Lanes<'_> {
    fn constant(&mut self, v: u64) -> Bool {
        let all = if self.p.wave64 { u64::MAX } else { u64::from(u32::MAX) };
        match v & all {
            0 => Bool::FALSE,
            v if v == all => Bool::TRUE,
            v => self.b.create_var(Atom::Constant(v), 0),
        }
    }

    fn operand(&mut self, inst: &Inst, op: &Operand) -> Option<(Bool, bool)> {
        match *op {
            Operand::Scalar { code, .. } if code != NULL => {
                let k = self.pair_read(inst, code)?;
                Some(self.mask(k))
            }
            Operand::Const(code @ 128..=208) => {
                let v = if code <= 192 { i64::from(code - 128) } else { 192 - i64::from(code) };
                Some((self.constant(v as u64), false))
            }
            Operand::Literal(x) => Some((self.constant(u64::from(x)), false)),
            _ => None,
        }
    }

    fn argument(
        &mut self,
        inst: &Inst,
        src: &[Operand],
        n: usize,
        derived: &mut bool,
    ) -> Option<Bool> {
        let (m, d) = self.operand(inst, src.get(n)?)?;
        *derived |= d;
        Some(m)
    }

    pub(super) fn scalar_op(&mut self, inst: &Inst) -> Option<Made> {
        let Fields::Sop { dst, src, .. } = &inst.fields else {
            return None;
        };
        let width = if self.p.wave64 { "_b64" } else { "_b32" };
        let op = inst.name().strip_prefix("s_")?.strip_suffix(width)?;
        let dest = match *dst {
            Some(Operand::Scalar { code, .. }) if code != NULL => self.pair_written(inst, code),
            _ => None,
        };
        let exec = self.pair_written(inst, EXEC);
        let (form, f) = match (op.strip_suffix("_saveexec"), op.strip_suffix("_wrexec")) {
            (Some(f), _) => (Form::Save, f),
            (None, Some(f)) => (Form::Write, f),
            (None, None) => (Form::Plain, op),
        };
        let mut derived = exec.is_some() || form != Form::Plain;
        if form != Form::Plain {
            let s = self.argument(inst, src, 0, &mut derived)?;
            let old = self.exec_of(inst);
            let new = self.combine(f, s, old)?;
            let kept = if form == Form::Save { old } else { new };
            let (dest, exec) = (dest.map(|k| (k, kept)), exec.map(|k| (k, new)));
            return Some(Made { dest, exec, derived, scc: Some(new) });
        }
        let (value, scc) = match f {
            "mov" => (self.argument(inst, src, 0, &mut derived)?, None),
            "not" => {
                let a = self.argument(inst, src, 0, &mut derived)?;
                let r = self.b.not(a);
                (r, Some(r))
            }
            "wqm" => {
                let a = self.argument(inst, src, 0, &mut derived)?;
                let (word, _) = dest.or(exec)?;
                let born = self.birth(word);
                let quad = self.b.create_var(Atom::Quad(word), born);
                let r = self.b.or(a, quad);
                (r, Some(r))
            }
            "cselect" => {
                let a = self.argument(inst, src, 0, &mut derived)?;
                let c = self.argument(inst, src, 1, &mut derived)?;
                let scc = inst.read(Reg::Scc)?;
                let r = if self.zero_after_loop(scc) {
                    c
                } else {
                    let born = self.birth(scc);
                    let uniform = self.b.create_var(Atom::Uniform(scc), born);
                    self.b.ite(uniform, a, c)
                };
                (r, None)
            }
            _ => {
                let a = self.argument(inst, src, 0, &mut derived)?;
                let c = self.argument(inst, src, 1, &mut derived)?;
                let r = self.combine(f, a, c)?;
                (r, Some(r))
            }
        };
        let (dest, exec) = (dest.map(|k| (k, value)), exec.map(|k| (k, value)));
        Some(Made { dest, exec, derived, scc })
    }

    fn combine(&mut self, op: &str, a: Bool, c: Bool) -> Option<Bool> {
        let b = &mut self.b;
        Some(match op {
            "and" => b.and(a, c),
            "or" => b.or(a, c),
            "xor" => b.xor(a, c),
            "andn2" => {
                let not_c = b.not(c);
                b.and(a, not_c)
            }
            "orn2" => {
                let not_c = b.not(c);
                b.or(a, not_c)
            }
            "andn1" => {
                let not_a = b.not(a);
                b.and(not_a, c)
            }
            "orn1" => {
                let not_a = b.not(a);
                b.or(not_a, c)
            }
            "nand" => {
                let r = b.and(a, c);
                b.not(r)
            }
            "nor" => {
                let r = b.or(a, c);
                b.not(r)
            }
            "xnor" => {
                let r = b.xor(a, c);
                b.not(r)
            }
            _ => return None,
        })
    }

    fn zero_after_loop(&self, scc: Value) -> bool {
        let Some(&(b, i)) = self.defs.get(&scc) else {
            return false;
        };
        let block = &self.p.blocks[b];
        let Exit::Branch { taken, .. } = block.exit else {
            return false;
        };
        let n = block.insts.len();
        if self.index[taken] > self.index[b] || i + 2 != n {
            return false;
        }
        let (writer, branch) = (&block.insts[i], &block.insts[n - 1]);
        let exec_lo = writer.write(Reg::S(EXEC));
        let exec_hi = writer.write(Reg::S(EXEC + 1));
        exec_lo.is_some()
            && branch.name() == "s_cbranch_execnz"
            && branch.read(Reg::S(EXEC)) == exec_lo
            && (!self.p.wave64 || branch.read(Reg::S(EXEC + 1)) == exec_hi)
    }

    pub(super) fn step(&mut self, inst: &Inst, now: Option<Bool>) {
        match &inst.fields {
            Fields::Sop { src, .. } => self.step_scalar(inst, src, now),
            Fields::Valu(valu) => self.step_vector(inst, valu),
            _ => {}
        }
    }

    fn step_scalar(&mut self, inst: &Inst, src: &[Operand], now: Option<Bool>) {
        let mut takes_mask = false;
        for op in src {
            let &Operand::Scalar { code, .. } = op else {
                continue;
            };
            if code == NULL {
                continue;
            }
            let Some(k) = self.pair_read(inst, code) else {
                continue;
            };
            let merged = self.phis.contains_key(&k.0) || self.phis.contains_key(&k.1);
            let derived = self.masks.contains_key(&k) || (merged && self.mask(k).1);
            takes_mask |= derived;
        }
        let touches_exec =
            inst.write(Reg::S(EXEC)).is_some() || inst.read(Reg::S(EXEC)).is_some();
        if (takes_mask || touches_exec)
            && let Some(made) = self.scalar_op(inst)
            && made.derived
        {
            self.file_made(inst, made, now);
        }
        let Some(scc) = inst.write(Reg::Scc) else {
            return;
        };
        if !takes_mask {
            return;
        }
        let name = inst.name();
        if let Some(equal) = mask_compare(name, self.p.wave64)
            && let [first, second] = src
        {
            let a = self.operand(inst, first);
            let c = self.operand(inst, second);
            if let (Some((a, _)), Some((c, _))) = (a, c) {
                let differ = self.b.xor(a, c);
                let bit = if equal { self.b.not(differ) } else { differ };
                self.scc_lane.insert(scc, bit);
                if equal {
                    self.scc_every.insert(scc);
                }
            }
        }
        if name.starts_with("s_bcnt1_i32_b")
            && let [only] = src
            && let Some((m, true)) = self.operand(inst, only)
        {
            let e = now.unwrap_or(Bool::TRUE);
            let own = self.b.given(m, e);
            if self.b.implies(m, e)
                && self.b.support(own).iter().all(|a| matches!(a, Atom::Uniform(_)))
            {
                self.scc_lane.insert(scc, own);
            }
        }
    }

    fn file_made(&mut self, inst: &Inst, made: Made, now: Option<Bool>) {
        for (k, m) in made.dest.into_iter().chain(made.exec) {
            self.masks.insert(k, m);
        }
        let exec_pair = made.exec.map(|(k, _)| k);
        if let Some((k, m)) = made.dest
            && (exec_pair == Some(k) || now.is_some_and(|n| self.b.implies(m, n)))
        {
            self.active.insert(k.0);
        }
        if let Some(k) = exec_pair {
            self.active.insert(k.0);
        }
        let (Some(scc), Some(bit)) = (inst.write(Reg::Scc), made.scc) else {
            return;
        };
        self.scc_lane.insert(scc, bit);
        if let Some(((lo, _), m)) = made.dest
            && made.exec.is_none()
            && m == bit
            && self.quad_sources.contains(&lo)
        {
            let born = self.birth(lo);
            let live = self.b.create_var(Atom::QuadLive(lo), born);
            self.scc_quad.insert(scc, live);
        }
    }

    fn step_vector(&mut self, inst: &Inst, valu: &Valu) {
        let e = self.exec_of(inst);
        let name = inst.name();
        let select = name == "v_cndmask_b32";
        if (select || name.contains("_co_ci_"))
            && let Some(&Operand::Scalar { code, .. }) = valu.src.get(2)
            && code != NULL
            && let Some(k) = self.pair_read(inst, code)
        {
            if select {
                let _ = self.mask(k);
            } else {
                self.seen.push(k);
            }
        }
        if matches!(name, "v_div_fmas_f32" | "v_div_fmas_f64")
            && let Some(k) = self.pair_read(inst, VCC)
        {
            let _ = self.mask(k);
        }
        if name.starts_with("v_cmpx") {
            if let Some(k) = self.pair_written(inst, EXEC) {
                self.write_lanes(k, e);
            }
            return;
        }
        let compare = if name.starts_with("v_cmp") { valu.dst } else { None };
        for op in [compare, valu.carry].into_iter().flatten() {
            if let Operand::Scalar { code, .. } = op
                && let Some(k) = self.pair_written(inst, code)
            {
                self.write_lanes(k, e);
            }
        }
    }

    fn write_lanes(&mut self, k: Key, e: Bool) {
        let born = self.birth(k.0);
        let lane = self.b.create_var(Atom::Lane(k.0), born);
        let m = self.b.and(e, lane);
        self.masks.insert(k, m);
        self.active.insert(k.0);
    }

    pub(super) fn branch_condition(&mut self, inst: &Inst) -> Bool {
        let e = self.exec_of(inst);
        match inst.name() {
            "s_cbranch_execz" => self.b.not(e),
            "s_cbranch_execnz" => e,
            name @ ("s_cbranch_vccz" | "s_cbranch_vccnz") => {
                let vcc = match self.pair_read(inst, VCC) {
                    Some(k) => self.mask(k).0,
                    None => Bool::FALSE,
                };
                let set = self.b.and(vcc, e);
                if name == "s_cbranch_vccnz" { set } else { self.b.not(set) }
            }
            name => {
                let Some(scc) = inst.read(Reg::Scc) else {
                    return Bool::FALSE;
                };
                let bit = match self.scc_quad.get(&scc).or_else(|| self.scc_lane.get(&scc)) {
                    Some(&bit) => bit,
                    None => {
                        let born = self.birth(scc);
                        self.b.create_var(Atom::Uniform(scc), born)
                    }
                };
                if name == "s_cbranch_scc1" { bit } else { self.b.not(bit) }
            }
        }
    }

    pub(super) fn wave_decision(&self, inst: &Inst) -> Option<bool> {
        match inst.name() {
            "s_cbranch_execnz" | "s_cbranch_vccnz" => Some(true),
            "s_cbranch_execz" | "s_cbranch_vccz" => Some(false),
            name @ ("s_cbranch_scc0" | "s_cbranch_scc1") => {
                let scc = inst.read(Reg::Scc)?;
                let every = self.scc_every.contains(&scc);
                self.scc_lane.contains_key(&scc).then_some((name == "s_cbranch_scc1") != every)
            }
            _ => None,
        }
    }
}
