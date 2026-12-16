// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Lower, Val, Why};
use crate::emit::bitcode::{Bin, Term, V};
use crate::gfx10::{Fields, Operand, Valu};
use crate::ir::{Inst, Reg, Value};

const OMOD_FACTORS: [u32; 3] = [0x4000_0000, 0x4080_0000, 0x3F00_0000];

impl Lower<'_> {
    pub(super) fn guard(&mut self, b: usize, i: usize) -> Result<Option<V>, Why> {
        if self.unguarded {
            return Ok(None);
        }
        let own = match self.x.st.guards[b][i] {
            Some(g) => {
                let c = self.cur;
                Some(self.boolean(g, c)?)
            }
            None => None,
        };
        let Some(gone) = self.gone(b)? else {
            return Ok(own);
        };
        let Some(own) = own else {
            return Ok(Some(gone.stays));
        };
        let key = (self.cur, own);
        if let Some(&both) = self.live_guards.get(&key) {
            return Ok(Some(both));
        }
        let c = self.cur;
        let both = self.s.m.bin(c, Bin::And, own, gone.stays);
        self.live_guards.insert(key, both);
        Ok(Some(both))
    }

    pub(super) fn record(&mut self, inst: &Inst, reg: Reg, val: Val) {
        self.vals
            .extend(inst.write(reg).map(|written| (written, val)));
    }

    pub(super) fn write(&mut self, inst: &Inst, reg: Reg, x: V, guard: Option<V>) {
        let placed = match dst_field(inst) {
            Some(field) if matches!(reg, Reg::V(_)) => self.place_field(inst, reg, x, field),
            _ => x,
        };
        self.write_placed(inst, reg, placed, guard);
    }

    pub(super) fn write_placed(&mut self, inst: &Inst, reg: Reg, x: V, guard: Option<V>) {
        let Some(new) = inst.write(reg) else { return };
        let vector = matches!(reg, Reg::V(_));
        let kept = self.without_replay(|l, replaying| {
            if replaying && vector {
                l.free.insert(new, x);
            }
            match guard {
                Some(g) if vector => {
                    let old = l.old_register(inst, reg, false);
                    let c = l.cur;
                    l.s.m.select(c, g, x, old)
                }
                _ => x,
            }
        });
        self.vals.insert(new, Val::I32(kept));
    }

    fn without_replay<R>(&mut self, write: impl FnOnce(&mut Self, bool) -> R) -> R {
        let replaying = std::mem::replace(&mut self.free_mode, false);
        let made = write(self, replaying);
        self.free_mode = replaying;
        made
    }

    pub(super) fn old_register(&mut self, inst: &Inst, reg: Reg, float: bool) -> V {
        let old = inst.read(reg);
        let already_read = old.is_some_and(|o| self.read_phis.contains(&o));
        let value = match old {
            Some(o) if float => self.float_of(o).ok(),
            Some(o) => self.i32_of(o).ok(),
            None => None,
        };
        let value = match value {
            Some(x) => x,
            None if float => self.s.m.f32(0),
            None => self.s.m.i32(0),
        };
        if let Some(o) = old
            && !already_read
        {
            self.read_phis.remove(&o);
        }
        value
    }

    fn place_field(&mut self, inst: &Inst, reg: Reg, x: V, (sel, unused): (u8, u8)) -> V {
        let (width, at) = super::values::field_of(sel);
        let c = self.cur;
        let left = self.s.m.i32(32 - width);
        let top = self.s.m.bin(c, Bin::Shl, x, left);
        let right = self.s.m.i32(32 - width - at);
        match unused {
            1 => self.s.m.bin(c, Bin::AShr, top, right),
            2 => {
                let field = self.s.m.bin(c, Bin::LShr, top, right);
                let old = inst.read(reg).and_then(|o| self.i32_of(o).ok());
                let old = old.unwrap_or_else(|| self.s.m.i32(0));
                let around = self.s.m.i32(!(((1u32 << width) - 1) << at));
                let kept = self.s.m.bin(c, Bin::And, old, around);
                self.s.m.bin(c, Bin::Or, kept, field)
            }
            _ => self.s.m.bin(c, Bin::LShr, top, right),
        }
    }

    pub(super) fn output_modifiers(&mut self, v: &Valu, f: V) -> V {
        let scaled = match v.omod {
            0 => f,
            omod => {
                let factor = self.s.m.f32(OMOD_FACTORS[usize::from(omod.min(3)) - 1]);
                let c = self.cur;
                self.s.m.bin(c, Bin::Mul, f, factor)
            }
        };
        if v.clamp {
            self.unary(7, scaled)
        } else {
            scaled
        }
    }

    pub(super) fn write_float(&mut self, inst: &Inst, f: V, guard: Option<V>) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a float result outside the vector ALU")
        };
        let f = self.output_modifiers(v, f);
        let Some(Operand::Vector { reg, .. }) = v.dst else {
            return Err("a float result outside a VGPR");
        };
        let dst = Reg::V(reg);
        let whole = inst.write(dst).filter(|_| dst_field(inst).is_none());
        match (whole, guard) {
            (Some(new), Some(g)) => self.merge_float(inst, (dst, new), f, g),
            (Some(new), None) => {
                let bits = self.as_int(f);
                self.write(inst, dst, bits, None);
                self.floats.insert(new, f);
            }
            (None, _) => {
                let bits = self.as_int(f);
                self.write(inst, dst, bits, guard);
            }
        }
        Ok(())
    }

    fn merge_float(&mut self, inst: &Inst, (dst, new): (Reg, Value), f: V, guard: V) {
        let (bits, merged) = self.without_replay(|l, replaying| {
            if replaying {
                let own = l.as_int(f);
                l.free.insert(new, own);
            }
            let before = l.old_register(inst, dst, true);
            let c = l.cur;
            let merged = l.s.m.select(c, guard, f, before);
            (l.as_int(merged), merged)
        });
        self.vals.insert(new, Val::I32(bits));
        self.floats.insert(new, merged);
    }

    pub(super) fn write_int(&mut self, inst: &Inst, x: V, guard: Option<V>) -> Result<(), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("an integer result outside the vector ALU")
        };
        if v.clamp || v.omod != 0 {
            return Err("integer output modifiers");
        }
        let (reg, under) = match v.dst {
            Some(Operand::Vector { reg, .. }) => (Reg::V(reg), guard),
            Some(Operand::Scalar { code, .. }) => (Reg::S(code), None),
            _ => return Err("a result without a register"),
        };
        self.write(inst, reg, x, under);
        Ok(())
    }

    pub(super) fn begin_guarded(&mut self, guard: Option<V>) -> Option<(usize, usize)> {
        let g = guard?;
        let inside = self.s.m.new_block();
        let join = self.s.m.new_block();
        let head = self.cur;
        self.s.m.terminate(head, Term::CondBr(g, inside, join));
        self.cur = inside;
        self.apart += 1;
        Some((head, join))
    }

    pub(super) fn end_guarded(&mut self, at: Option<(usize, usize)>, values: &[(V, V)]) -> Vec<V> {
        let Some((head, join)) = at else {
            return values.iter().map(|&(inside, _)| inside).collect();
        };
        let last = std::mem::replace(&mut self.cur, join);
        self.s.m.terminate(last, Term::Br(join));
        self.apart = self.apart.saturating_sub(1);
        let mut joined = Vec::with_capacity(values.len());
        for &(inside, around) in values {
            let ty = self.s.m.type_of(inside);
            let phi = self.s.m.phi(join, ty);
            self.s.m.set_phi(phi, vec![(inside, last), (around, head)]);
            joined.push(phi);
        }
        joined
    }
}

fn dst_field(inst: &Inst) -> Option<(u8, u8)> {
    match &inst.fields {
        Fields::Valu(v) => v
            .sdwa
            .filter(|sd| sd.dst_sel < 6)
            .map(|sd| (sd.dst_sel, sd.dst_unused)),
        _ => None,
    }
}
