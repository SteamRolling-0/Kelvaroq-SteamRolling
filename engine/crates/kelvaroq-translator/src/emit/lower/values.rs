// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Lower, Val, Why};
use crate::emit::bitcode::{Bin, Cast, V};
use crate::emit::shader::flags;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{Inst, Reg, Value};

pub(super) const MISSING_OPERAND: Why = "a missing operand";
pub(super) const UNREAD_OPERAND: Why = "an unread operand";
pub(super) const SPECIAL_OPERAND: Why = "a special operand (vccz, execz, scc, lds_direct)";
const WIDE_MODIFIERS: Why = "64-bit operand modifiers";

const INV_TWO_PI_HALF: u32 = 0x3118;

impl Lower<'_> {
    pub(super) fn get(&mut self, v: Value) -> Result<Val, Why> {
        if self.phi_at.contains_key(&v) {
            self.read_phis.insert(v);
        }
        if self.free_mode
            && let Some(&x) = self.free.get(&v)
        {
            return Ok(Val::I32(x));
        }
        let st = self.x.st;
        let mask = st.masks.contains_key(&v) || st.highs.contains_key(&v);
        match self.vals.get(&v).copied() {
            None | Some(Val::Missing(_)) if self.mask_as_data && mask => {
                return self.mask_dword(v).map(Val::I32);
            }
            Some(Val::Missing(why)) => return Err(why),
            Some(known) => return Ok(known),
            None => {}
        }
        if let Some(&(param, dword)) = self.params.get(&v) {
            let val = self.user(param, dword);
            self.vals.insert(v, val);
            return Ok(val);
        }
        match self.lazy_barycentric(v) {
            Some(loaded) => loaded.map(|()| self.vals[&v]),
            None => Err("a value defined after its use"),
        }
    }

    pub(super) fn as_float(&mut self, x: V) -> V {
        let (c, f32t) = (self.cur, self.s.t.f32);
        self.s.m.cast(c, Cast::Bitcast, x, f32t)
    }

    pub(super) fn as_int(&mut self, f: V) -> V {
        let (c, i32t) = (self.cur, self.s.t.i32);
        self.s.m.cast(c, Cast::Bitcast, f, i32t)
    }

    pub(super) fn float_of(&mut self, v: Value) -> Result<V, Why> {
        match self.floats.get(&v) {
            Some(&made) => Ok(made),
            None => self.i32_of(v).map(|x| self.as_float(x)),
        }
    }

    pub(super) fn operand(&mut self, inst: &Inst, op: &Operand) -> Result<V, Why> {
        self.read_operand(inst, op, false)
    }

    pub(super) fn half_operand(&mut self, inst: &Inst, op: &Operand) -> Result<V, Why> {
        self.read_operand(inst, op, true)
    }

    fn read_operand(&mut self, inst: &Inst, op: &Operand, half: bool) -> Result<V, Why> {
        let constant = match *op {
            Operand::Scalar { code, .. } if code != NULL => {
                return self.dword_of(inst, Reg::S(code));
            }
            Operand::Vector { reg, .. } => return self.dword_of(inst, Reg::V(reg)),
            Operand::Attr { .. } => return Err("an attribute operand"),
            Operand::Scalar { .. } => 0,
            Operand::Literal(bits) => bits,
            Operand::Const(code @ 240..=248) if half => inline_half(code),
            Operand::Const(code) => crate::resource::inline(code).ok_or(SPECIAL_OPERAND)?,
        };
        Ok(self.s.m.i32(constant))
    }

    pub(super) fn source_select(inst: &Inst, k: usize) -> Option<(u8, bool)> {
        let Fields::Valu(v) = &inst.fields else {
            return None;
        };
        let sdwa = v.sdwa?;
        if k >= 2 {
            return None;
        }
        let select = sdwa.src_sel[k];
        (select < 6).then_some((select, sdwa.sext >> k & 1 != 0))
    }

    pub(super) fn extract_field(&mut self, x: V, select: (u8, bool)) -> V {
        let (width, at) = field_of(select.0);
        let c = self.cur;
        let up = self.s.m.i32(32 - width - at);
        let raised = self.s.m.bin(c, Bin::Shl, x, up);
        let down = self.s.m.i32(32 - width);
        self.s.m.bin(
            c,
            if select.1 { Bin::AShr } else { Bin::LShr },
            raised,
            down,
        )
    }

    pub(super) fn float_src(&mut self, inst: &Inst, k: usize) -> Result<V, Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a float source outside the vector ALU")
        };
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        let mut f = if let Some(select) = Self::source_select(inst, k) {
            let x = self.operand(inst, op)?;
            let x = self.extract_field(x, select);
            self.as_float(x)
        } else if let (0, Some(x)) = (k, self.src0) {
            self.as_float(x)
        } else {
            match *op {
                Operand::Vector { reg, .. } => self.register_float(inst, Reg::V(reg))?,
                Operand::Scalar { code, .. } if code != NULL => {
                    self.register_float(inst, Reg::S(code))?
                }
                _ => {
                    let x = self.operand(inst, op)?;
                    self.as_float(x)
                }
            }
        };
        if v.abs >> k & 1 != 0 {
            f = self.unary(6, f);
        }
        if v.neg >> k & 1 != 0 {
            let negative_zero = self.s.m.f32(0x8000_0000);
            let c = self.cur;
            f = self.s.m.bin(c, Bin::Sub, negative_zero, f);
        }
        Ok(f)
    }

    pub(super) fn same_float_sources(&self, inst: &Inst, j: usize, k: usize) -> bool {
        let Fields::Valu(v) = &inst.fields else {
            return false;
        };
        let (Some(a), Some(b)) = (v.src.get(j), v.src.get(k)) else {
            return false;
        };
        let through_dpp = self.src0.is_some() && (j == 0 || k == 0);
        let modifiers = |n: usize| (v.abs >> n & 1, v.neg >> n & 1);
        a == b
            && !through_dpp
            && Self::source_select(inst, j) == Self::source_select(inst, k)
            && modifiers(j) == modifiers(k)
    }

    pub(super) fn src(&mut self, inst: &Inst, k: usize) -> Result<V, Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("an integer source outside the vector ALU")
        };
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        if (v.abs | v.neg) >> k & 1 != 0 {
            return Err("integer operand modifiers");
        }
        if let (0, Some(x)) = (k, self.src0) {
            return Ok(x);
        }
        let x = self.operand(inst, op)?;
        Ok(match Self::source_select(inst, k) {
            Some(select) => self.extract_field(x, select),
            None => x,
        })
    }

    pub(super) fn vgprs(&mut self, inst: &Inst, op: &Operand, n: u8) -> Result<Vec<V>, Why> {
        let Operand::Vector { reg, .. } = *op else {
            return Err("a vector operand");
        };
        (0..n)
            .map(|k| self.dword_of(inst, Reg::V(reg + k)))
            .collect()
    }

    pub(super) fn int64_src(&mut self, inst: &Inst, k: usize) -> Result<V, Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a 64-bit source outside the vector ALU")
        };
        if (v.abs | v.neg) >> k & 1 != 0 || v.sdwa.is_some() || v.dpp.is_some() {
            return Err(WIDE_MODIFIERS);
        }
        let i64t = self.s.m.int(64);
        self.s.flags |= flags::INT64;
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        if let Some(first) = pair_start(op) {
            let (lo, hi) = self.dword_pair(inst, first)?;
            return Ok(self.join64(lo, hi));
        }
        if let Operand::Const(code @ 128..=208) = *op {
            let x = crate::resource::inline(code).ok_or("a special operand")?;
            return Ok(self.s.m.int_const(i64t, i64::from(x as i32)));
        }
        let x = self.operand(inst, op)?;
        let c = self.cur;
        Ok(self.s.m.cast(c, Cast::ZExt, x, i64t))
    }

    pub(super) fn float64_src(&mut self, inst: &Inst, k: usize) -> Result<(V, V), Why> {
        let Fields::Valu(v) = &inst.fields else {
            panic!("a 64-bit source outside the vector ALU")
        };
        if v.sdwa.is_some() || v.dpp.is_some() {
            return Err(WIDE_MODIFIERS);
        }
        let op = v.src.get(k).ok_or(MISSING_OPERAND)?;
        let (lo, mut hi) = if let Some(first) = pair_start(op) {
            self.dword_pair(inst, first)?
        } else {
            match *op {
                Operand::Const(128) => (self.s.m.i32(0), self.s.m.i32(0)),
                Operand::Const(code @ 240..=248) => {
                    let (lo, hi) = inline_double(code);
                    (self.s.m.i32(lo), self.s.m.i32(hi))
                }
                Operand::Literal(x) => (self.s.m.i32(0), self.s.m.i32(x)),
                _ => return Err("a 64-bit float operand"),
            }
        };
        let c = self.cur;
        if v.abs >> k & 1 != 0 {
            let magnitude = self.s.m.i32(0x7FFF_FFFF);
            hi = self.s.m.bin(c, Bin::And, hi, magnitude);
        }
        if v.neg >> k & 1 != 0 {
            let sign = self.s.m.i32(0x8000_0000);
            hi = self.s.m.bin(c, Bin::Xor, hi, sign);
        }
        Ok((lo, hi))
    }

    pub(super) fn join64(&mut self, lo: V, hi: V) -> V {
        let wide = self.s.m.int(64);
        let c = self.cur;
        let [low, high] = [lo, hi].map(|half| self.s.m.cast(c, Cast::ZExt, half, wide));
        let place = self.s.m.int_const(wide, 32);
        let raised = self.s.m.bin(c, Bin::Shl, high, place);
        self.s.m.bin(c, Bin::Or, low, raised)
    }

    pub(super) fn split64(&mut self, x: V) -> (V, V) {
        let (c, i64t, i32t) = (self.cur, self.s.m.int(64), self.s.t.i32);
        let k32 = self.s.m.int_const(i64t, 32);
        let lo = self.s.m.cast(c, Cast::Trunc, x, i32t);
        let high = self.s.m.bin(c, Bin::LShr, x, k32);
        let hi = self.s.m.cast(c, Cast::Trunc, high, i32t);
        (lo, hi)
    }

    fn dword_of(&mut self, inst: &Inst, reg: Reg) -> Result<V, Why> {
        let v = inst.read(reg).ok_or(UNREAD_OPERAND)?;
        self.i32_of(v)
    }

    fn dword_pair(&mut self, inst: &Inst, first: Reg) -> Result<(V, V), Why> {
        let lo = self.dword_of(inst, first)?;
        let second = match first {
            Reg::V(r) => Reg::V(r + 1),
            Reg::S(c) => Reg::S(c + 1),
            Reg::Scc => Reg::Scc,
        };
        let hi = self.dword_of(inst, second)?;
        Ok((lo, hi))
    }

    fn register_float(&mut self, inst: &Inst, reg: Reg) -> Result<V, Why> {
        let v = inst.read(reg).ok_or(UNREAD_OPERAND)?;
        self.float_of(v)
    }
}

fn pair_start(op: &Operand) -> Option<Reg> {
    match *op {
        Operand::Vector { reg, .. } => Some(Reg::V(reg)),
        Operand::Scalar { code, .. } if code != NULL => Some(Reg::S(code)),
        _ => None,
    }
}

pub(super) fn field_of(select: u8) -> (u32, u32) {
    if select < 4 {
        (8, 8 * u32::from(select))
    } else {
        (16, 16 * u32::from(select - 4))
    }
}

pub(super) fn inline_half(code: u8) -> u32 {
    assert!(
        (240..=248).contains(&code),
        "{code} is no float inline constant"
    );
    if code == 248 {
        return INV_TWO_PI_HALF;
    }
    let k = u32::from(code - 240);
    (k & 1) << 15 | (14 + k / 2) << 10
}

fn inline_double(code: u8) -> (u32, u32) {
    if code == 248 {
        let bits = (std::f64::consts::FRAC_1_PI / 2.0).to_bits();
        return (bits as u32, (bits >> 32) as u32);
    }
    let k = u32::from(code - 240);
    (0, (k & 1) << 31 | (1022 + k / 2) << 20)
}
