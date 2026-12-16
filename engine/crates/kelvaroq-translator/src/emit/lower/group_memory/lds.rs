// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{Lower, Why, idle_lds_reads_on, quad_swizzle};
use crate::emit::bitcode::{Bin, Rmw, V, pred};
use crate::gfx10::Operand;
use crate::ir::{Inst, Reg};

pub(super) struct Ds<'l, 'a> {
    pub(super) at: usize,
    pub(super) l: &'l mut Lower<'a>,
    pub(super) inst: &'l Inst,
    pub(super) name: &'static str,
    pub(super) guard: Option<V>,
    pub(super) offset: u32,
    pub(super) pair: (u8, u8),
    pub(super) dst: Option<u8>,
    pub(super) addr: Option<Operand>,
    pub(super) data: &'l [Operand],
}

#[derive(Clone, Copy)]
struct Reach {
    base: V,
    idle: Option<V>,
    bound: Option<u32>,
}

#[derive(Clone, Copy)]
enum Atomic {
    Rmw(Rmw),
    Compare,
    Float(bool),
}

#[derive(Clone, Copy)]
struct Elements {
    list: [(u32, u32); 2],
    count: usize,
}

impl Elements {
    fn used(&self) -> &[(u32, u32)] {
        &self.list[..self.count]
    }
}

fn width_of(name: &str) -> u32 {
    match name.rsplit('_').next() {
        Some("b64") => 2,
        Some("b96") => 3,
        Some("b128") => 4,
        _ => 1,
    }
}

fn narrow(name: &str) -> Option<(&str, u32)> {
    let base = name.strip_suffix("_hi").unwrap_or(name);
    let base = base.strip_suffix("_d16").unwrap_or(base);
    let bits = match base {
        "ds_read_u8" | "ds_read_i8" | "ds_write_b8" => 8,
        "ds_read_u16" | "ds_read_i16" | "ds_write_b16" => 16,
        _ => return None,
    };
    let taken = base == name
        || (name.ends_with("_d16") && base.starts_with("ds_read"))
        || name.ends_with("_d16_hi");
    taken.then_some((base, bits))
}

fn atomic_of(name: &str) -> Option<Atomic> {
    let operation = name.strip_prefix("ds_").unwrap_or(name);
    let is = |other: &str| {
        operation
            .split("_rtn")
            .flat_map(str::chars)
            .eq(other.chars())
    };
    let atomic = [
        ("add_u32", Atomic::Rmw(Rmw::Add)),
        ("sub_u32", Atomic::Rmw(Rmw::Sub)),
        ("and_b32", Atomic::Rmw(Rmw::And)),
        ("or_b32", Atomic::Rmw(Rmw::Or)),
        ("xor_b32", Atomic::Rmw(Rmw::Xor)),
        ("min_i32", Atomic::Rmw(Rmw::Min)),
        ("max_i32", Atomic::Rmw(Rmw::Max)),
        ("min_u32", Atomic::Rmw(Rmw::UMin)),
        ("max_u32", Atomic::Rmw(Rmw::UMax)),
        ("wrxchg_b32", Atomic::Rmw(Rmw::Xchg)),
        ("cmpst_b32", Atomic::Compare),
        ("max_f32", Atomic::Float(true)),
        ("min_f32", Atomic::Float(false)),
    ];
    atomic
        .iter()
        .find(|(other, _)| is(other))
        .map(|&(_, atomic)| atomic)
}

fn swizzle_pattern(offset: u32) -> [u32; 4] {
    let mut pick = [0; 4];
    for (p, lane) in (0u32..).zip(pick.iter_mut()) {
        *lane = if offset & 0x8000 != 0 {
            (offset >> (2 * p)) & 3
        } else {
            let (and, or, xor) = (offset & 3, (offset >> 5) & 3, (offset >> 10) & 3);
            ((p & and) | or) ^ xor
        };
    }
    pick
}

impl Ds<'_, '_> {
    fn int(&mut self, x: u32) -> V {
        self.l.s.m.i32(x)
    }

    fn bin(&mut self, op: Bin, a: V, b: V) -> V {
        let c = self.l.cur;
        self.l.s.m.bin(c, op, a, b)
    }

    fn select(&mut self, g: V, x: V, y: V) -> V {
        let c = self.l.cur;
        self.l.s.m.select(c, g, x, y)
    }

    fn vgpr(&mut self, op: Operand) -> Result<V, Why> {
        let read = self.l.vgprs(self.inst, &op, 1)?;
        Ok(read[0])
    }

    fn write_dst(&mut self, reg: u8, x: V, guard: Option<V>) {
        let inst = self.inst;
        self.l.write(inst, Reg::V(reg), x, guard);
    }

    pub(super) fn swizzle(&mut self) -> Result<(), Why> {
        let quad = quad_swizzle(self.offset);
        let mesh_quad = self.l.s.mesh.is_some() && quad;
        if !mesh_quad {
            self.l.allow_cross_lane(quad)?;
        }
        let source = self.addr.ok_or("a swizzle source")?;
        let mut x = self.vgpr(source)?;
        if let Some(g) = self.guard
            && self.l.rules.swizzle_exec
        {
            let zero = self.int(0);
            x = self.l.s.m.select(self.at, g, x, zero);
        }
        if self.l.s.pixel && quad {
            let r = self.l.quad_read(x, swizzle_pattern(self.offset));
            let reg = self.dst.ok_or("a swizzle result")?;
            self.write_dst(reg, r, self.guard);
            return Ok(());
        }
        let lane = self.l.lane_index();
        let source_lane = if self.offset & 0x8000 != 0 {
            let three = self.int(3);
            let one = self.int(1);
            let place = self.at_bin(Bin::And, lane, three);
            let shift = self.at_bin(Bin::Shl, place, one);
            let fields = self.int(self.offset & 0xFF);
            let picked = self.at_bin(Bin::LShr, fields, shift);
            let picked = self.at_bin(Bin::And, picked, three);
            let quad_base = self.int(0xFFFF_FFFC);
            let base = self.at_bin(Bin::And, lane, quad_base);
            self.at_bin(Bin::Or, base, picked)
        } else {
            let and = self.int((self.offset & 0x1F) | 0xFFFF_FFE0);
            let or = self.int((self.offset >> 5) & 0x1F);
            let xor = self.int((self.offset >> 10) & 0x1F);
            let kept = self.at_bin(Bin::And, lane, and);
            let set = self.at_bin(Bin::Or, kept, or);
            self.at_bin(Bin::Xor, set, xor)
        };
        let r = if mesh_quad {
            self.l.quad_read_at(x, source_lane)
        } else {
            self.l.read_lane(x, source_lane)
        };
        let reg = self.dst.ok_or("a swizzle result")?;
        self.write_dst(reg, r, self.guard);
        Ok(())
    }

    fn at_bin(&mut self, op: Bin, a: V, b: V) -> V {
        self.l.s.m.bin(self.at, op, a, b)
    }

    pub(super) fn permute(&mut self) -> Result<(), Why> {
        self.l.allow_cross_lane(false)?;
        let address = self.addr.ok_or("a permute address")?;
        let address = self.vgpr(address)?;
        let source = *self.data.first().ok_or("a permute source")?;
        let mut x = self.vgpr(source)?;
        let offset = self.int(self.offset);
        let byte = self.at_bin(Bin::Add, address, offset);
        let two = self.int(2);
        let lane = self.at_bin(Bin::LShr, byte, two);
        let low = self.int(31);
        let mut lane = self.at_bin(Bin::And, lane, low);
        if self.l.guest_wave() == 64 {
            let own = self.l.lane_index();
            let half = self.int(32);
            let upper = self.bin(Bin::And, own, half);
            lane = self.bin(Bin::Or, lane, upper);
        }
        if let Some(g) = self.guard {
            let zero = self.int(0);
            x = self.select(g, x, zero);
        }
        let r = self.l.read_lane(x, lane);
        let reg = self.dst.ok_or("a permute result")?;
        self.write_dst(reg, r, self.guard);
        Ok(())
    }

    pub(super) fn memory(&mut self) -> Result<(), Why> {
        if self.l.s.lds_dwords == 0 {
            return Err("LDS the program does not allocate");
        }
        let address = self.addr.ok_or("an LDS address")?;
        let base = self.vgpr(address)?;
        let idle = self
            .guard
            .filter(|_| idle_lds_reads_on() && self.name.starts_with("ds_read"));
        let reach = Reach {
            base,
            idle,
            bound: self.l.lds_bound(),
        };
        if let Some((base_name, bits)) = narrow(self.name) {
            return self.narrow_access(reach, base_name, bits);
        }
        if let Some(rest) = self.name.strip_prefix("ds_read") {
            return self.read_dwords(reach, rest);
        }
        if let Some(rest) = self.name.strip_prefix("ds_write") {
            return self.write_dwords(reach, rest);
        }
        self.atomic(reach)
    }

    fn dword_at(&mut self, reach: Reach, bytes: u32) -> (V, Option<V>) {
        let offset = self.int(bytes);
        let byte = self.bin(Bin::Add, reach.base, offset);
        let two = self.int(2);
        let mut index = self.bin(Bin::LShr, byte, two);
        if let Some(g) = reach.idle {
            let zero = self.int(0);
            index = self.select(g, index, zero);
        }
        let inside = reach.bound.map(|dwords| {
            let limit = self.int(dwords);
            let c = self.l.cur;
            let inside = self.l.s.m.cmp(c, pred::IULT, index, limit);
            let last = self.int(dwords.saturating_sub(1));
            index = self.select(inside, index, last);
            inside
        });
        let lds = self.l.s.lds();
        let c = self.l.cur;
        (self.l.s.m.element(c, lds, index), inside)
    }

    fn store_guard(&mut self, inside: Option<V>) -> Option<V> {
        match (self.guard, inside) {
            (Some(g), Some(inside)) => Some(self.bin(Bin::And, g, inside)),
            (g, None) => g,
            (None, inside) => inside,
        }
    }

    fn elements(&self, rest: &str) -> Option<Elements> {
        let width = width_of(self.name);
        if rest.starts_with('2') {
            let stride = if self.name.contains("st64") { 64 } else { 1 };
            let element = 4 * width * stride;
            let (first, second) = self.pair;
            let list = [
                (u32::from(first) * element, width),
                (u32::from(second) * element, width),
            ];
            return Some(Elements { list, count: 2 });
        }
        matches!(rest, "_b32" | "_b64" | "_b96" | "_b128").then_some(Elements {
            list: [(self.offset, width), (0, 0)],
            count: 1,
        })
    }

    fn narrow_access(&mut self, reach: Reach, base_name: &str, bits: u32) -> Result<(), Why> {
        let (pointer, inside) = self.dword_at(reach, self.offset);
        let offset = self.int(self.offset);
        let byte = self.at_bin(Bin::Add, reach.base, offset);
        let three = self.int(3);
        let within = self.bin(Bin::And, byte, three);
        let shift = self.bin(Bin::Shl, within, three);
        let field = self.int((1 << bits) - 1);
        let sixteen_bit_dst = base_name != self.name;
        if !self.name.starts_with("ds_read") {
            return self.narrow_write(pointer, inside, shift, field, sixteen_bit_dst);
        }
        let reg = self.dst.ok_or("an LDS read result")?;
        let c = self.l.cur;
        let dword = self.l.s.m.load(c, pointer);
        let dword = self.l.lds_bounded(dword, inside);
        let mut value = self.bin(Bin::LShr, dword, shift);
        if base_name.contains("_i") {
            let up = self.int(32 - bits);
            value = self.bin(Bin::Shl, value, up);
            value = self.bin(Bin::AShr, value, up);
        } else {
            value = self.bin(Bin::And, value, field);
        }
        if sixteen_bit_dst {
            let old = match self.inst.read(Reg::V(reg)) {
                Some(old) => self.l.i32_of(old)?,
                None => self.int(0),
            };
            let low = self.int(0xFFFF);
            value = self.bin(Bin::And, value, low);
            let kept = if self.name.ends_with("_hi") {
                let sixteen = self.int(16);
                value = self.bin(Bin::Shl, value, sixteen);
                low
            } else {
                self.int(0xFFFF_0000)
            };
            let others = self.bin(Bin::And, old, kept);
            value = self.bin(Bin::Or, others, value);
        }
        self.write_dst(reg, value, self.guard);
        Ok(())
    }

    fn narrow_write(
        &mut self,
        pointer: V,
        inside: Option<V>,
        shift: V,
        field: V,
        from_high: bool,
    ) -> Result<(), Why> {
        let source = *self.data.first().ok_or("an LDS write")?;
        let mut x = self.vgpr(source)?;
        if from_high {
            let sixteen = self.int(16);
            x = self.bin(Bin::LShr, x, sixteen);
        }
        x = self.bin(Bin::And, x, field);
        x = self.bin(Bin::Shl, x, shift);
        let mask = self.bin(Bin::Shl, field, shift);
        let all = self.int(0xFFFF_FFFF);
        let keep = self.bin(Bin::Xor, mask, all);
        let guard = self.store_guard(inside);
        let at = self.l.begin_guarded(guard);
        let c = self.l.cur;
        self.l.s.m.atomic(c, Rmw::And, pointer, keep);
        self.l.s.m.atomic(c, Rmw::Or, pointer, x);
        self.l.end_guarded(at, &[]);
        Ok(())
    }

    fn read_dwords(&mut self, reach: Reach, rest: &str) -> Result<(), Why> {
        let elements = self
            .elements(rest)
            .ok_or("an LDS read of bytes or halves")?;
        let reg = self.dst.ok_or("an LDS read result")?;
        let mut next = reg;
        for &(bytes, dwords) in elements.used() {
            for k in 0..dwords {
                let (pointer, inside) = self.dword_at(reach, bytes.wrapping_add(4 * k));
                let c = self.l.cur;
                let x = self.l.s.m.load(c, pointer);
                let x = self.l.lds_bounded(x, inside);
                self.write_dst(next, x, self.guard);
                next = next.wrapping_add(1);
            }
        }
        Ok(())
    }

    fn write_dwords(&mut self, reach: Reach, rest: &str) -> Result<(), Why> {
        let elements = self
            .elements(rest)
            .ok_or("an LDS write of bytes or halves")?;
        let mut writes = [(0, reach.base); 8];
        let mut count = 0;
        for (n, &(bytes, dwords)) in elements.used().iter().enumerate() {
            let operand = *self.data.get(n).ok_or("an LDS write")?;
            let values = self.l.vgprs(self.inst, &operand, dwords as u8)?;
            for (k, x) in (0u32..).zip(values) {
                writes[count] = (bytes.wrapping_add(4 * k), x);
                count += 1;
            }
        }
        let writes = &writes[..count];
        if reach.bound.is_none() {
            let at = self.l.begin_guarded(self.guard);
            for &(bytes, x) in writes {
                let (pointer, _) = self.dword_at(reach, bytes);
                let c = self.l.cur;
                self.l.s.m.store(c, pointer, x);
            }
            self.l.end_guarded(at, &[]);
            return Ok(());
        }
        for &(bytes, x) in writes {
            let (pointer, inside) = self.dword_at(reach, bytes);
            let guard = self.store_guard(inside);
            let at = self.l.begin_guarded(guard);
            let c = self.l.cur;
            self.l.s.m.store(c, pointer, x);
            self.l.end_guarded(at, &[]);
        }
        Ok(())
    }

    fn atomic(&mut self, reach: Reach) -> Result<(), Why> {
        let atomic = atomic_of(self.name).ok_or("an LDS operation")?;
        let first = *self.data.first().ok_or("an LDS atomic")?;
        let value = self.vgpr(first)?;
        let second = match self.data.get(1).copied() {
            Some(op) => Some(self.vgpr(op)?),
            None => None,
        };
        let held = self.dst.and_then(|reg| self.inst.read(Reg::V(reg)));
        let mut outside = match held {
            Some(old) => {
                let old = self.l.i32_of(old);
                let zero = self.int(0);
                old.unwrap_or(zero)
            }
            None => self.int(0),
        };
        let (pointer, inside) = self.dword_at(reach, self.offset);
        if inside.is_some() {
            let zero = self.int(0);
            outside = match self.guard {
                Some(g) => self.l.s.m.select(self.at, g, zero, outside),
                None => zero,
            };
        }
        let guard = self.store_guard(inside);
        let at = self.l.begin_guarded(guard);
        let old = match atomic {
            Atomic::Float(max) => self.l.lds_float_min_max(pointer, value, max),
            Atomic::Rmw(Rmw::Add) if crate::emit::by_hash::current_lowering().exchanged_adds => {
                self.l.lds_exchanged_add(pointer, value)
            }
            Atomic::Rmw(op) => {
                let c = self.l.cur;
                self.l.s.m.atomic(c, op, pointer, value)
            }
            Atomic::Compare => {
                let new = second.ok_or("an LDS compare")?;
                let c = self.l.cur;
                self.l.s.m.cmpxchg(c, pointer, value, new)
            }
        };
        let old = self.l.end_guarded(at, &[(old, outside)])[0];
        if let Some(reg) = self.dst {
            self.write_dst(reg, old, None);
        }
        Ok(())
    }
}
