// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(test)]
mod format_tests;
mod formats;

use super::scalar_memory::RawOrder;
use super::{Lower, Why, zero_stride_null};
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::emit::shader::flags;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{Inst, Reg};
use crate::native::ResourceType;
use crate::resource::{Address, CODE, MEMORY, Site, Source};

const ADDRESS: Why = "a buffer address";
const RESULT: Why = "a buffer result";
const STORE_DATA: Why = "buffer store data";
const ATOMIC_DATA: Why = "buffer atomic data";
const UNKNOWN_STRIDE: Why = "a structured buffer of unknown stride";

const UAV_BIT: u32 = 0x1000;

#[derive(Clone, Copy)]
enum Atomic {
    Binary(u32),
    CompareSwap,
}

struct Shape {
    store: bool,
    atomic: Option<Atomic>,
    narrow: Option<(u32, bool)>,
    d16: bool,
    typed: bool,
    channels: u8,
}

impl Shape {
    fn of(name: &'static str) -> Result<Self, Why> {
        let atomic = match name.strip_prefix("buffer_atomic_") {
            None => None,
            Some(op) => Some(match op {
                "add" => Atomic::Binary(0),
                "and" => Atomic::Binary(1),
                "or" => Atomic::Binary(2),
                "xor" => Atomic::Binary(3),
                "smin" => Atomic::Binary(4),
                "smax" => Atomic::Binary(5),
                "umin" => Atomic::Binary(6),
                "umax" => Atomic::Binary(7),
                "swap" => Atomic::Binary(8),
                "cmpswap" => Atomic::CompareSwap,
                _ => return Err(name),
            }),
        };
        let narrow = match name {
            "buffer_load_ubyte" | "buffer_store_byte" => Some((8, false)),
            "buffer_load_sbyte" => Some((8, true)),
            "buffer_load_ushort" | "buffer_store_short" => Some((16, false)),
            "buffer_load_sshort" => Some((16, true)),
            _ => None,
        };
        let (typed, channels) = if atomic.is_some() || narrow.is_some() {
            (false, 1)
        } else {
            let rest = ["buffer_load_", "buffer_store_", "tbuffer_load_"]
                .into_iter()
                .find_map(|prefix| name.strip_prefix(prefix));
            let format = rest
                .and_then(|r| r.strip_prefix("format_"))
                .map(|r| r.strip_prefix("d16_").unwrap_or(r));
            match (rest, format) {
                (Some("dword"), _) => (false, 1),
                (Some("dwordx2"), _) => (false, 2),
                (Some("dwordx3"), _) => (false, 3),
                (Some("dwordx4"), _) => (false, 4),
                (_, Some("x")) => (true, 1),
                (_, Some("xy")) => (true, 2),
                (_, Some("xyz")) => (true, 3),
                (_, Some("xyzw")) => (true, 4),
                _ => return Err(name),
            }
        };
        Ok(Shape {
            store: name.starts_with("buffer_store_"),
            atomic,
            narrow,
            d16: name.starts_with("buffer_") && name.contains("_format_d16_"),
            typed,
            channels,
        })
    }
}

struct Access<'s> {
    site: Site,
    guard: Option<V>,
    src: &'s Source,
    half: Option<(u8, u32)>,
    byte: V,
    index: Option<V>,
    uav: bool,
    undef: V,
}

impl Access<'_> {
    fn kind(&self, kind: u32) -> u32 {
        if self.uav { kind | UAV_BIT } else { kind }
    }
}

#[derive(Clone, Copy)]
enum GlobalRead {
    Dwords(u8),
    Narrow { bits: u32, signed: bool },
}

impl GlobalRead {
    fn of(name: &'static str) -> Result<Self, Why> {
        let suffix = name
            .strip_prefix("global_load_")
            .ok_or("a global memory write")?;
        Ok(match suffix {
            "dword" => GlobalRead::Dwords(1),
            "dwordx2" => GlobalRead::Dwords(2),
            "dwordx3" => GlobalRead::Dwords(3),
            "dwordx4" => GlobalRead::Dwords(4),
            "ubyte" => GlobalRead::Narrow {
                bits: 8,
                signed: false,
            },
            "sbyte" => GlobalRead::Narrow {
                bits: 8,
                signed: true,
            },
            "ushort" => GlobalRead::Narrow {
                bits: 16,
                signed: false,
            },
            "sshort" => GlobalRead::Narrow {
                bits: 16,
                signed: true,
            },
            _ => return Err(name),
        })
    }
}

impl Lower<'_> {
    pub(super) fn lower_buffer(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let Fields::Buffer {
            addr,
            soffset,
            offset,
            offen,
            idxen,
            format,
            lds,
            tfe,
            cache,
            ..
        } = inst.fields
        else {
            unreachable!("a buffer access without MUBUF or MTBUF fields")
        };
        let name = inst.name();
        if matches!(name, "buffer_gl0_inv" | "buffer_gl1_inv") {
            return Ok(());
        }
        if lds || tfe {
            return Err("a buffer access to LDS or with tfe");
        }
        if format.is_some() && !name.starts_with("tbuffer_load_format_") {
            return Err(name);
        }
        let guard = self.guard(b, i)?;
        let shape = Shape::of(name)?;
        let site = (b, i);

        let Operand::Vector { reg: address, .. } = addr else {
            return Err(ADDRESS);
        };
        let mut index = if idxen {
            Some(self.buffer_address_dword(inst, address)?)
        } else {
            None
        };
        let mut byte = self.s.m.i32(u32::from(offset));
        if offen {
            let reg = if idxen { address + 1 } else { address };
            let added = self.buffer_address_dword(inst, reg)?;
            byte = self.s.m.bin(self.cur, Bin::Add, byte, added);
        }
        if !matches!(
            soffset,
            Operand::Scalar { code: NULL, .. } | Operand::Const(128)
        ) {
            let added = self.operand(inst, &soffset)?;
            byte = self.s.m.bin(self.cur, Bin::Add, byte, added);
        }

        let src = self
            .descriptors
            .get(&(site, false))
            .copied()
            .ok_or("an untracked buffer")?;
        let range = self.used_kind(src);
        let half = if shape.typed {
            self.half_place(src, inst)
        } else {
            None
        };
        let (fixed, computed) = self.built_view_offset(src)?;
        if fixed != 0 {
            let fixed = self.s.m.i32(fixed);
            byte = self.s.m.bin(self.cur, Bin::Add, byte, fixed);
        }
        if let Some(term) = computed {
            byte = self.s.m.bin(self.cur, Bin::Add, byte, term);
        }

        self.descriptor_state.zero_strides.remove(&site);
        let slot_stride = self.slot_stride(src)?;
        if let (Some(stride), Some(element)) = (slot_stride, index)
            && !shape.typed
            && range.is_none()
        {
            let scaled = self.s.m.bin(self.cur, Bin::Mul, element, stride);
            byte = self.s.m.bin(self.cur, Bin::Add, scaled, byte);
            index = None;
            if zero_stride_null() {
                self.descriptor_state.zero_strides.insert(site, stride);
            }
        }
        if let (Some(element), Some(r)) = (index, range)
            && !shape.typed
            && r.kind != ResourceType::Cbv
            && r.stride >= 4
            && r.stride % 4 == 0
        {
            let stride = self.s.m.i32(r.stride);
            let scaled = self.s.m.bin(self.cur, Bin::Mul, element, stride);
            byte = self.s.m.bin(self.cur, Bin::Add, scaled, byte);
            index = None;
        }
        if !shape.typed && range.is_some_and(|r| r.kind == ResourceType::Cbv) {
            if let Some(element) = index {
                let row = self.s.m.i32(16);
                let rows = self.s.m.bin(self.cur, Bin::Mul, element, row);
                byte = self.s.m.bin(self.cur, Bin::Add, rows, byte);
            }
            return self.constant_view_load(inst, site, src, guard, byte, shape.channels);
        }

        let uav = shape.store
            || shape.atomic.is_some()
            || range.is_some_and(|r| r.kind == ResourceType::Uav);
        let i32t = self.s.t.i32;
        let undef = self.s.m.undef(i32t);
        if !shape.typed
            && let Some(element) = index
            && range.is_some_and(|r| r.stride == 1)
        {
            byte = self.s.m.bin(self.cur, Bin::Add, element, byte);
            index = None;
        }
        if (!shape.typed || format.is_some())
            && index.is_none()
            && let Some(shift) = self.view_shift(src)?
        {
            byte = self.shifted(byte, shift);
        }
        let access = Access {
            site,
            guard,
            src,
            half,
            byte,
            index,
            uav,
            undef,
        };
        if let Some((bits, signed)) = shape.narrow {
            return self.narrow_buffer_access(inst, &access, bits, signed, shape.store);
        }
        if let Some(op) = shape.atomic {
            return self.buffer_atomic(inst, &access, op, cache.glc);
        }
        if shape.store {
            return self.buffer_store(inst, &access, &shape, offen || offset != 0);
        }
        if let Some(format) = format {
            return self.format_buffer_load(inst, &access, format, shape.channels);
        }
        self.buffer_load(inst, &access, &shape, offen || offset != 0)
    }

    pub(super) fn lower_global(&mut self, inst: &Inst, b: usize, i: usize) -> Result<(), Why> {
        let site = (b, i);
        let address = self.scalar.get(&site).copied();
        if address.is_some_and(|a| a.param == MEMORY) {
            return self.memory_flat(inst, b, i);
        }
        let read = GlobalRead::of(inst.name())?;
        let address = address.ok_or("an untracked global address")?;
        let guard = self.guard(b, i)?;
        let Fields::Flat {
            dst: Some(Operand::Vector { reg, .. }),
            ..
        } = inst.fields
        else {
            return Err("a global load result");
        };
        let (view, byte) = self.global_place(site, address)?;
        match read {
            GlobalRead::Dwords(count) => {
                for k in 0..count {
                    let at = self.byte_of_dword(byte, u32::from(k));
                    let word = self.global_view_dword(view, at)?;
                    self.write(inst, Reg::V(reg + k), word, guard);
                }
            }
            GlobalRead::Narrow { bits, signed } => {
                let low = self.buffer_word_at_byte(byte, |l, at| l.global_view_dword(view, at))?;
                let c = self.cur;
                let rest = self.s.m.i32(32 - bits);
                let top = self.s.m.bin(c, Bin::Shl, low, rest);
                let down = if signed { Bin::AShr } else { Bin::LShr };
                let x = self.s.m.bin(c, down, top, rest);
                self.write(inst, Reg::V(reg), x, guard);
            }
        }
        Ok(())
    }

    fn global_place(&mut self, site: Site, address: Address) -> Result<(Option<V>, V), Why> {
        let mut byte = self.s.m.i32(address.offset);
        if let Some(term) = address.dynamic {
            let added = self.i32_of(term)?;
            byte = self.s.m.bin(self.cur, Bin::Add, byte, added);
        }
        if address.param == CODE {
            return Ok((None, byte));
        }
        if let Some(bias) = self.root_bias(address.param) {
            byte = self.s.m.bin(self.cur, Bin::Add, byte, bias);
        }
        let root = Source::Built {
            address,
            bits: 0,
            words: [0, 0],
        };
        let h = self.handle(site, &root, false, (11, 0))?;
        Ok((Some(h), byte))
    }

    fn buffer_address_dword(&mut self, inst: &Inst, reg: u8) -> Result<V, Why> {
        let v = inst.read(Reg::V(reg)).ok_or(ADDRESS)?;
        self.i32_of(v)
    }

    fn constant_view_load(
        &mut self,
        inst: &Inst,
        site: Site,
        src: &Source,
        guard: Option<V>,
        byte: V,
        channels: u8,
    ) -> Result<(), Why> {
        let Some(Operand::Vector { reg, .. }) = buffer_data(inst) else {
            return Err(RESULT);
        };
        let placed = self.table_constants(src)?;
        if placed.is_some() {
            self.note_constants(src, None);
        }
        let h = match placed {
            Some((h, _)) => h,
            None => self.handle(site, src, false, (13, 0x1_0000))?,
        };
        for k in 0..channels {
            let at = self.byte_of_dword(byte, u32::from(k));
            let word = match placed {
                Some((_, begin)) => self.constants_dword(h, begin, at),
                None => self.cbv_dword(h, at),
            };
            self.write(inst, Reg::V(reg + k), word, guard);
        }
        Ok(())
    }

    fn narrow_buffer_access(
        &mut self,
        inst: &Inst,
        access: &Access<'_>,
        bits: u32,
        signed: bool,
        store: bool,
    ) -> Result<(), Why> {
        if access.index.is_some() {
            return Err("a byte or 16-bit buffer access by index");
        }
        let byte = access.byte;
        let h = self.handle(access.site, access.src, false, (access.kind(11), 0))?;
        let c = self.cur;
        let three = self.s.m.i32(3);
        let within = self.s.m.bin(c, Bin::And, byte, three);
        let aligned = self.s.m.bin(c, Bin::Sub, byte, within);
        let shift = self.s.m.bin(c, Bin::Shl, within, three);
        let four = self.s.m.i32(4);
        let next = self.s.m.bin(c, Bin::Add, aligned, four);
        let field = self.s.m.i32(if bits == 8 { 0xFF } else { 0xFFFF });
        let zero = self.s.m.i32(0);
        let eight = self.s.m.i32(8);
        let straddles = self.s.m.cmp(c, pred::EQ, within, three);

        if !store {
            let low = self.raw_view_dword(h, aligned, RawOrder::MaskFirst);
            let mut x = self.s.m.bin(c, Bin::LShr, low, shift);
            if bits == 16 {
                let high = self.raw_view_dword(h, next, RawOrder::MaskFirst);
                let high = self.s.m.bin(c, Bin::Shl, high, eight);
                let high = self.s.m.select(c, straddles, high, zero);
                x = self.s.m.bin(c, Bin::Or, x, high);
            }
            x = self.s.m.bin(c, Bin::And, x, field);
            if signed {
                let rest = self.s.m.i32(32 - bits);
                x = self.s.m.bin(c, Bin::Shl, x, rest);
                x = self.s.m.bin(c, Bin::AShr, x, rest);
            }
            let Some(Operand::Vector { reg, .. }) = buffer_data(inst) else {
                return Err(RESULT);
            };
            self.write(inst, Reg::V(reg), x, access.guard);
            return Ok(());
        }

        let data = buffer_data(inst).ok_or(STORE_DATA)?;
        let value = self.vgprs(inst, &data, 1)?[0];
        let value = self.s.m.bin(c, Bin::And, value, field);
        let every = self.s.m.i32(0xFFFF_FFFF);
        let in_place = self.s.m.bin(c, Bin::Shl, field, shift);
        let keep = self.s.m.bin(c, Bin::Xor, in_place, every);
        let set = self.s.m.bin(c, Bin::Shl, value, shift);
        let keep_next = self.s.m.i32(0xFFFF_FF00);
        let set_next = self.s.m.bin(c, Bin::LShr, value, eight);
        let and = self.s.m.i32(1);
        let or = self.s.m.i32(2);
        let outer = self.begin_guarded(access.guard);
        self.buffer_atomic_op(h, and, aligned, access.undef, keep);
        self.buffer_atomic_op(h, or, aligned, access.undef, set);
        if bits == 16 {
            let inner = self.begin_guarded(Some(straddles));
            self.buffer_atomic_op(h, and, next, access.undef, keep_next);
            self.buffer_atomic_op(h, or, next, access.undef, set_next);
            self.end_guarded(inner, &[]);
        }
        self.end_guarded(outer, &[]);
        Ok(())
    }

    fn buffer_atomic(
        &mut self,
        inst: &Inst,
        access: &Access<'_>,
        op: Atomic,
        returns: bool,
    ) -> Result<(), Why> {
        let data = buffer_data(inst).ok_or(ATOMIC_DATA)?;
        let width = if matches!(op, Atomic::CompareSwap) {
            2
        } else {
            1
        };
        let values = self.vgprs(inst, &data, width)?;
        if access.index.is_some() {
            return Err(UNKNOWN_STRIDE);
        }
        let h = self.handle(access.site, access.src, false, (access.kind(11), 0))?;
        let Operand::Vector { reg, .. } = data else {
            return Err(ATOMIC_DATA);
        };
        let before = match inst.read(Reg::V(reg)) {
            Some(v) if returns => self.i32_of(v)?,
            _ => self.s.m.i32(0),
        };
        let at = self.begin_guarded(access.guard);
        let old = match op {
            Atomic::CompareSwap => {
                let i32t = self.s.t.i32;
                let undef = access.undef;
                let args = [h, access.byte, undef, undef, values[1], values[0]];
                self.s.op(
                    self.cur,
                    "atomicCompareExchange.i32",
                    Attr::NoUnwind,
                    i32t,
                    79,
                    &args,
                )
            }
            Atomic::Binary(code) => {
                let code = self.s.m.i32(code);
                self.buffer_atomic_op(h, code, access.byte, access.undef, values[0])
            }
        };
        let old = self.end_guarded(at, &[(old, before)])[0];
        if returns {
            self.write(inst, Reg::V(reg), old, None);
        }
        Ok(())
    }

    fn buffer_store(
        &mut self,
        inst: &Inst,
        access: &Access<'_>,
        shape: &Shape,
        offset: bool,
    ) -> Result<(), Why> {
        let channels = shape.channels;
        let regs = if shape.d16 {
            channels.div_ceil(2)
        } else {
            channels
        };
        let data = buffer_data(inst).ok_or(STORE_DATA)?;
        let mut values = self.vgprs(inst, &data, regs)?;
        if shape.d16 {
            let packed = values;
            values = Vec::with_capacity(usize::from(channels));
            for k in 0..usize::from(channels) {
                let c = self.cur;
                let mut x = packed[k / 2];
                if k % 2 == 1 {
                    let sixteen = self.s.m.i32(16);
                    x = self.s.m.bin(c, Bin::LShr, x, sixteen);
                }
                x = if access.half.is_some() {
                    let low = self.s.m.i32(0xFFFF);
                    self.s.m.bin(c, Bin::And, x, low)
                } else {
                    self.widened_half_bits(x)
                };
                values.push(x);
            }
        }
        let (opcode, function, mut args) = if shape.typed {
            if channels != 4 || offset {
                return Err("a typed buffer store of some channels or at an offset");
            }
            let halves = access.half.is_some();
            if let Some(place) = access.half {
                self.half_views.insert(place);
                self.half_accesses += 1;
            }
            let props = (access.kind(10), if halves { 0x405 } else { 0x409 });
            let h = self.handle(access.site, access.src, false, props)?;
            let zero = self.s.m.i32(0);
            let mut args = vec![h, access.index.unwrap_or(zero), access.undef];
            if halves {
                args.extend(values);
                (69, "bufferStore.i32", args)
            } else {
                for x in values {
                    args.push(self.as_float(x));
                }
                (69, "bufferStore.f32", args)
            }
        } else {
            if access.index.is_some() {
                return Err(UNKNOWN_STRIDE);
            }
            let h = self.handle(access.site, access.src, false, (access.kind(11), 0))?;
            let mut args = vec![h, access.byte, access.undef];
            args.extend(values);
            args.resize(7, access.undef);
            (140, "rawBufferStore.i32", args)
        };
        if shape.typed {
            args.push(self.s.m.i8(15));
        } else {
            args.push(self.s.m.i8((1 << channels) - 1));
            args.push(self.s.m.i32(4));
        }
        let at = self.begin_guarded(access.guard);
        let void = self.s.t.void;
        self.s
            .op(self.cur, function, Attr::NoUnwind, void, opcode, &args);
        self.end_guarded(at, &[]);
        Ok(())
    }

    fn format_buffer_load(
        &mut self,
        inst: &Inst,
        access: &Access<'_>,
        format: u8,
        channels: u8,
    ) -> Result<(), Why> {
        if access.index.is_some() {
            return Err("a typed-format load by index");
        }
        let h = self.handle(access.site, access.src, false, (access.kind(11), 0))?;
        let Some(Operand::Vector { reg, .. }) = buffer_data(inst) else {
            return Err(RESULT);
        };
        let values = self.decode_buffer_format(h, access.byte, format, u32::from(channels))?;
        for (k, x) in (0u8..).zip(values) {
            self.write(inst, Reg::V(reg + k), x, access.guard);
        }
        Ok(())
    }

    fn buffer_load(
        &mut self,
        inst: &Inst,
        access: &Access<'_>,
        shape: &Shape,
        offset: bool,
    ) -> Result<(), Why> {
        let channels = shape.channels;
        let (line, halves) = if shape.typed {
            if offset || matches!(access.byte, V::Inst(_)) {
                return Err("a typed buffer load at an offset");
            }
            if access.uav {
                self.s.flags |= flags::TYPED_UAV_LOADS;
            }
            let zero = self.s.m.i32(0);
            let element = access.index.unwrap_or(zero);
            match access.half {
                Some(place) => {
                    self.half_views.insert(place);
                    self.half_accesses += 1;
                    let h =
                        self.handle(access.site, access.src, false, (access.kind(10), 0x405))?;
                    let i32t = self.s.t.i32;
                    let ret = self.s.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
                    let args = [h, element, access.undef];
                    (
                        self.s
                            .op(self.cur, "bufferLoad.i32", Attr::ReadOnly, ret, 68, &args),
                        true,
                    )
                }
                None => {
                    let h =
                        self.handle(access.site, access.src, false, (access.kind(10), 0x409))?;
                    let ret = self.s.t.res_ret;
                    let args = [h, element, access.undef];
                    (
                        self.s
                            .op(self.cur, "bufferLoad.f32", Attr::ReadOnly, ret, 68, &args),
                        false,
                    )
                }
            }
        } else {
            let mask = self.s.m.i8((1 << channels) - 1);
            let align = self.s.m.i32(4);
            if access.index.is_some() {
                return Err(UNKNOWN_STRIDE);
            }
            let h = self.handle(access.site, access.src, false, (access.kind(11), 0))?;
            let ret = self.s.t.res_ret;
            let args = [h, access.byte, access.undef, mask, align];
            (
                self.s.op(
                    self.cur,
                    "rawBufferLoad.f32",
                    Attr::ReadOnly,
                    ret,
                    139,
                    &args,
                ),
                false,
            )
        };
        let Some(Operand::Vector { reg, .. }) = buffer_data(inst) else {
            return Err(RESULT);
        };
        if shape.d16 {
            let sixteen = self.s.m.i32(16);
            for k in 0..channels.div_ceil(2) {
                let high = (2 * k + 1 < channels)
                    .then(|| self.buffer_half_channel(line, 2 * k + 1, halves));
                let low = self.buffer_half_channel(line, 2 * k, halves);
                let x = match high {
                    Some(high) => {
                        let c = self.cur;
                        let high = self.s.m.bin(c, Bin::Shl, high, sixteen);
                        self.s.m.bin(c, Bin::Or, low, high)
                    }
                    None => low,
                };
                self.write(inst, Reg::V(reg + k), x, access.guard);
            }
        } else {
            for k in 0..channels {
                let element = self.s.m.extract(self.cur, line, u32::from(k));
                let x = if halves {
                    element
                } else {
                    self.as_int(element)
                };
                self.write(inst, Reg::V(reg + k), x, access.guard);
            }
        }
        Ok(())
    }

    fn buffer_half_channel(&mut self, line: V, channel: u8, halves: bool) -> V {
        let element = self.s.m.extract(self.cur, line, u32::from(channel));
        if halves {
            let low = self.s.m.i32(0xFFFF);
            self.s.m.bin(self.cur, Bin::And, element, low)
        } else {
            self.f16_bits(element, false)
        }
    }

    fn buffer_atomic_op(&mut self, h: V, code: V, at: V, undef: V, value: V) -> V {
        let i32t = self.s.t.i32;
        self.s.op(
            self.cur,
            "atomicBinOp.i32",
            Attr::NoUnwind,
            i32t,
            78,
            &[h, code, at, undef, undef, value],
        )
    }

    fn global_view_dword(&mut self, view: Option<V>, at: V) -> Result<V, Why> {
        match view {
            None => self.code_table_dword(at),
            Some(h) => Ok(self.raw_view_dword(h, at, RawOrder::UndefFirst)),
        }
    }

    fn buffer_word_at_byte(
        &mut self,
        byte: V,
        read: impl FnOnce(&mut Self, V) -> Result<V, Why>,
    ) -> Result<V, Why> {
        let whole = self.s.m.i32(!3);
        let three = self.s.m.i32(3);
        let aligned = self.s.m.bin(self.cur, Bin::And, byte, whole);
        let word = read(self, aligned)?;
        let c = self.cur;
        let within = self.s.m.bin(c, Bin::And, byte, three);
        let shift = self.s.m.bin(c, Bin::Shl, within, three);
        Ok(self.s.m.bin(c, Bin::LShr, word, shift))
    }

    fn widened_half_bits(&mut self, x: V) -> V {
        let f32t = self.s.t.f32;
        let c = self.cur;
        let wide = self
            .s
            .op(c, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[x]);
        self.as_int(wide)
    }
}

fn buffer_data(inst: &Inst) -> Option<Operand> {
    match inst.fields {
        Fields::Buffer { data, .. } => data,
        _ => None,
    }
}
