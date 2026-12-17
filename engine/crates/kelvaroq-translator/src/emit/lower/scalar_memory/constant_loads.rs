// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::{Lower, Why};
use super::{RawOrder, scalar_dwords};
use crate::emit::bitcode::{Attr, Bin, V, pred};
use crate::emit::shader::flags;
use crate::gfx10::{Fields, NULL, Operand};
use crate::ir::{Inst, Reg, Value};
use crate::native::ResourceType;
use crate::resource::{Address, CODE, Site, Source};

const RAW_VIEW: (u32, u32) = (11, 0);

const CONSTANT_BUFFER: (u32, u32) = (13, 0x1_0000);

type Rows = Vec<(u32, V)>;

impl Lower<'_> {
    pub(super) fn load_code_constants(&mut self, inst: &Inst, address: Address) -> Result<(), Why> {
        let Fields::Smem {
            data: Some(Operand::Scalar { code, .. }),
            ..
        } = inst.fields
        else {
            return Err("a scalar load");
        };
        let count = inst
            .name()
            .strip_prefix("s_load_dword")
            .and_then(scalar_dwords)
            .ok_or("a scalar load from the code")?;
        let mut start = self.s.m.i32(address.offset);
        if let Some(term) = address.dynamic {
            let mut added = self.i32_of(term)?;
            if self.written_to_vgpr(term) {
                self.s.flags |= flags::WAVE_OPS;
                let i32t = self.s.t.i32;
                added = self.s.op(
                    self.cur,
                    "waveReadLaneFirst.i32",
                    Attr::NoUnwind,
                    i32t,
                    118,
                    &[added],
                );
            }
            start = self.s.m.bin(self.cur, Bin::Add, start, added);
        }
        for k in 0..count {
            let at = self.byte_of_dword(start, u32::from(k));
            let word = self.code_table_dword(at)?;
            self.write(inst, Reg::S(code + k), word, None);
        }
        Ok(())
    }

    pub(super) fn load_buffer_constants(&mut self, inst: &Inst, site: Site) -> Result<(), Why> {
        const WHY: Why = "a scalar buffer load";
        let count = inst
            .name()
            .strip_prefix("s_buffer_load_dword")
            .and_then(scalar_dwords)
            .ok_or(WHY)?;
        let Fields::Smem {
            data: Some(Operand::Scalar { code, .. }),
            offset,
            soffset,
            ..
        } = inst.fields
        else {
            return Err(WHY);
        };
        let src = self
            .descriptors
            .get(&(site, false))
            .copied()
            .ok_or("an untracked descriptor")?;
        let range = self.used_kind(src);
        let (fixed, computed) = self.built_view_offset(src)?;
        let first_byte = (offset as u32).wrapping_add(fixed);
        let mut start = self.s.m.i32(first_byte);
        if let Some(term) = computed {
            start = self.s.m.bin(self.cur, Bin::Add, start, term);
        }
        let no_soffset = matches!(soffset, Operand::Scalar { code: NULL, .. });
        if !no_soffset {
            let added = self.operand(inst, &soffset)?;
            start = self.s.m.bin(self.cur, Bin::Add, start, added);
        }
        let known = (computed.is_none() && no_soffset).then_some(first_byte);
        let count = u32::from(count);

        if let Source::Built { address, .. } = src
            && address.param == CODE
        {
            for k in 0..count {
                let at = self.byte_of_dword(start, k);
                let word = self.code_table_dword(at)?;
                self.write(inst, Reg::S(code + k as u8), word, None);
            }
            return Ok(());
        }
        if range.is_none()
            && let Some(stride) = self.slot_stride(src)?
        {
            let words = self.heap_buffer_constants(site, src, start, count, stride)?;
            for (k, word) in (0u8..).zip(words) {
                self.write(inst, Reg::S(code + k), word, None);
            }
            return Ok(());
        }
        if range.is_some_and(|r| r.kind == ResourceType::Srv) {
            let h = self.handle(site, src, false, RAW_VIEW)?;
            let shift = self.view_shift(src)?;
            for k in 0..count {
                let word = self.view_constant_dword(h, start, k, shift);
                self.write(inst, Reg::S(code + k as u8), word, None);
            }
            return Ok(());
        }
        if let (Some(register), Some(base)) = (self.direct_register(src), known) {
            self.note_constants(src, Some(base.saturating_add(4 * count)));
            let h = self.s.direct_cbv_handle(register);
            let before = self.direct_rows(register);
            let mut rows: Rows = Vec::new();
            for k in 0..count {
                let byte = base + 4 * k;
                let row = match rows.iter().find(|(held, _)| *held == byte >> 4) {
                    Some((_, row)) => *row,
                    None => {
                        let index = self.s.m.i32(byte >> 4);
                        let index = self.s.m.bin(self.cur, Bin::Add, before, index);
                        let row = self.s.op(
                            self.cur,
                            "cbufferLoadLegacy.i32",
                            Attr::ReadOnly,
                            self.s.t.cbuf_ret,
                            59,
                            &[h, index],
                        );
                        rows.push((byte >> 4, row));
                        row
                    }
                };
                let word = self.s.m.extract(self.cur, row, (byte >> 2) & 3);
                self.write(inst, Reg::S(code + k as u8), word, None);
            }
            return Ok(());
        }
        if let Some((h, begin)) = self.table_constants(src)? {
            self.note_constants(src, known.map(|b| b.saturating_add(4 * count)));
            let mut rows = Rows::new();
            for k in 0..count {
                let word = match known {
                    Some(b) => {
                        let line = self.constant_row(&mut rows, b + 4 * k, |l, row| {
                            l.constants_row(h, begin, row)
                        });
                        self.as_int(line)
                    }
                    None => {
                        let at = self.byte_of_dword(start, k);
                        self.constants_dword(h, begin, at)
                    }
                };
                self.write(inst, Reg::S(code + k as u8), word, None);
            }
            return Ok(());
        }
        let h = self.handle(site, src, false, CONSTANT_BUFFER)?;
        let mut rows = Rows::new();
        for k in 0..count {
            let word = match known {
                Some(b) => self.constant_row(&mut rows, b + 4 * k, |l, row| {
                    let row = l.s.m.i32(row);
                    let cbuf_ret = l.s.t.cbuf_ret;
                    l.s.op(
                        l.cur,
                        "cbufferLoadLegacy.i32",
                        Attr::ReadOnly,
                        cbuf_ret,
                        59,
                        &[h, row],
                    )
                }),
                None => {
                    let at = self.byte_of_dword(start, k);
                    self.cbv_dword(h, at)
                }
            };
            self.write(inst, Reg::S(code + k as u8), word, None);
        }
        Ok(())
    }

    fn heap_buffer_constants(
        &mut self,
        site: Site,
        src: &Source,
        start: V,
        count: u32,
        stride: V,
    ) -> Result<Vec<V>, Why> {
        let zero = self.s.m.i32(0);
        let viewed = self.s.m.cmp(self.cur, pred::NE, stride, zero);
        let raw = self.begin_guarded(Some(viewed));
        let h = self.handle(site, src, false, RAW_VIEW)?;
        let shift = self.view_shift(src)?;
        let mut through_view = Vec::with_capacity(count as usize);
        for k in 0..count {
            let word = self.view_constant_dword(h, start, k, shift);
            through_view.push((word, zero));
        }
        let through_view = self.end_guarded(raw, &through_view);
        let unviewed = self.s.m.cmp(self.cur, pred::EQ, stride, zero);
        let constant = self.begin_guarded(Some(unviewed));
        let h = self.handle(site, src, false, CONSTANT_BUFFER)?;
        let mut either = Vec::with_capacity(count as usize);
        for (k, &other) in (0..count).zip(&through_view) {
            let at = self.byte_of_dword(start, k);
            either.push((self.cbv_dword(h, at), other));
        }
        Ok(self.end_guarded(constant, &either))
    }

    fn view_constant_dword(&mut self, h: V, start: V, k: u32, shift: Option<V>) -> V {
        let mut at = self.byte_of_dword(start, k);
        if let Some(shift) = shift {
            at = self.shifted(at, shift);
        }
        self.raw_view_dword(h, at, RawOrder::MaskFirst)
    }

    fn constant_row(
        &mut self,
        rows: &mut Rows,
        byte: u32,
        read: impl FnOnce(&mut Self, u32) -> V,
    ) -> V {
        let row = byte >> 4;
        let line = match rows.iter().find(|&&(held, _)| held == row) {
            Some(&(_, line)) => line,
            None => {
                let line = read(self, row);
                rows.push((row, line));
                line
            }
        };
        self.s.m.extract(self.cur, line, (byte >> 2) & 3)
    }

    fn written_to_vgpr(&self, v: Value) -> bool {
        let p = self.x.p;
        self.def_block.get(&v).is_some_and(|&b| {
            p.blocks[b].insts.iter().any(|i| {
                i.writes
                    .iter()
                    .any(|&(reg, w)| w == v && matches!(reg, Reg::V(_)))
            })
        })
    }
}
