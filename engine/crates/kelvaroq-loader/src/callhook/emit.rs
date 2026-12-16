// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const RAX: u8 = 0;
pub(crate) const RCX: u8 = 1;
pub(crate) const RDX: u8 = 2;
pub(crate) const RBX: u8 = 3;
pub(crate) const RSP: u8 = 4;
pub(crate) const R8: u8 = 8;
pub(crate) const R9: u8 = 9;
pub(crate) const R10: u8 = 10;
pub(crate) const R11: u8 = 11;

#[derive(Default)]
pub(crate) struct Asm {
    code: Vec<u8>,
}

impl Asm {
    pub(crate) fn code(&self) -> &[u8] {
        &self.code
    }

    pub(crate) fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.code.extend_from_slice(bytes);
        self
    }

    fn rex_w(&mut self, reg: u8, rm: u8) {
        self.code.push(0x48 | ((reg >> 3) << 2) | (rm >> 3));
    }

    fn rex_b_if_high(&mut self, rm: u8) {
        if rm >= 8 {
            self.code.push(0x41);
        }
    }

    pub(crate) fn mov_imm64(&mut self, reg: u8, value: u64) -> &mut Self {
        self.rex_w(0, reg);
        self.code.push(0xB8 | (reg & 7));
        self.raw(&value.to_le_bytes())
    }

    pub(crate) fn mov(&mut self, dst: u8, src: u8) -> &mut Self {
        self.rex_w(src, dst);
        self.raw(&[0x89, 0xC0 | ((src & 7) << 3) | (dst & 7)])
    }

    pub(crate) fn jmp_reg(&mut self, reg: u8) -> &mut Self {
        self.rex_b_if_high(reg);
        self.raw(&[0xFF, 0xE0 | (reg & 7)])
    }

    pub(crate) fn enter_with(&mut self, data: u64, entry: u64) -> &mut Self {
        self.mov_imm64(R11, data).mov_imm64(RAX, entry).jmp_reg(RAX)
    }

    pub(crate) fn call_reg(&mut self, reg: u8) -> &mut Self {
        self.rex_b_if_high(reg);
        self.raw(&[0xFF, 0xD0 | (reg & 7)])
    }

    pub(crate) fn jmp_abs(&mut self, target: u64) -> &mut Self {
        self.raw(&[0xFF, 0x25, 0, 0, 0, 0]).raw(&target.to_le_bytes())
    }

    pub(crate) fn push(&mut self, reg: u8) -> &mut Self {
        self.rex_b_if_high(reg);
        self.raw(&[0x50 | (reg & 7)])
    }

    pub(crate) fn pop(&mut self, reg: u8) -> &mut Self {
        self.rex_b_if_high(reg);
        self.raw(&[0x58 | (reg & 7)])
    }

    pub(crate) fn pushf(&mut self) -> &mut Self {
        self.raw(&[0x9C])
    }

    pub(crate) fn popf(&mut self) -> &mut Self {
        self.raw(&[0x9D])
    }

    pub(crate) fn ret(&mut self) -> &mut Self {
        self.raw(&[0xC3])
    }

    pub(crate) fn align_rsp(&mut self) -> &mut Self {
        self.raw(&[0x48, 0x83, 0xE4, 0xF0])
    }

    pub(crate) fn sub_rsp(&mut self, bytes: u32) -> &mut Self {
        self.raw(&[0x48, 0x81, 0xEC]).raw(&bytes.to_le_bytes())
    }

    pub(crate) fn add_rsp(&mut self, bytes: u32) -> &mut Self {
        self.raw(&[0x48, 0x81, 0xC4]).raw(&bytes.to_le_bytes())
    }

    fn memory8(&mut self, reg: u8, base: u8, disp: i8) {
        self.code.push(0x40 | ((reg & 7) << 3) | (base & 7));
        if base & 7 == RSP {
            self.code.push(0x24);
        }
        self.code.push(disp as u8);
    }

    pub(crate) fn lea(&mut self, dst: u8, base: u8, disp: i8) -> &mut Self {
        self.rex_w(dst, base);
        self.code.push(0x8D);
        self.memory8(dst, base, disp);
        self
    }

    pub(crate) fn add_keeping_flags(&mut self, reg: u8, disp: i32) -> &mut Self {
        self.rex_w(reg, reg);
        self.code.push(0x8D);
        self.code.push(0x80 | ((reg & 7) << 3) | (reg & 7));
        if reg & 7 == RSP {
            self.code.push(0x24);
        }
        self.raw(&disp.to_le_bytes())
    }

    pub(crate) fn store_xmm(&mut self, base: u8, disp: i8, xmm: u8) -> &mut Self {
        self.code.push(0xF3);
        if xmm >= 8 || base >= 8 {
            self.code.push(0x40 | ((xmm >> 3) << 2) | (base >> 3));
        }
        self.raw(&[0x0F, 0x7F]);
        self.memory8(xmm, base, disp);
        self
    }

    pub(crate) fn load_xmm(&mut self, xmm: u8, base: u8, disp: i8) -> &mut Self {
        self.code.push(0xF3);
        if xmm >= 8 || base >= 8 {
            self.code.push(0x40 | ((xmm >> 3) << 2) | (base >> 3));
        }
        self.raw(&[0x0F, 0x6F]);
        self.memory8(xmm, base, disp);
        self
    }

    pub(crate) fn load_tls_array(&mut self, reg: u8) -> &mut Self {
        self.code.push(0x65);
        self.rex_w(reg, 0);
        self.raw(&[0x8B, 0x04 | ((reg & 7) << 3), 0x25, 0x58, 0, 0, 0])
    }
}
