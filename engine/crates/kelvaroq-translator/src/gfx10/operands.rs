// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod alu;
mod memory;

use super::{Encoding, Instruction, isa};

pub const NULL: u8 = 125;

const VCC: u8 = 106;

const EXEC: u8 = 126;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    Scalar { code: u8, dwords: u8 },
    Vector { reg: u8, dwords: u8 },
    Const(u8),
    Literal(u32),
    Attr { index: u8, chan: u8, high: bool },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cache {
    pub glc: bool,
    pub slc: bool,
    pub dlc: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sdwa {
    pub dst_sel: u8,
    pub dst_unused: u8,
    pub src_sel: [u8; 2],
    pub sext: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dpp {
    Row { ctrl: u16, row_mask: u8, bank_mask: u8, bound_ctrl: bool, fi: bool },
    Lanes { sel: u32, fi: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Valu {
    pub dst: Option<Operand>,
    pub carry: Option<Operand>,
    pub src: Vec<Operand>,
    pub neg: u8,
    pub abs: u8,
    pub neg_hi: u8,
    pub opsel: u8,
    pub opsel_hi: u8,
    pub clamp: bool,
    pub omod: u8,
    pub sdwa: Option<Sdwa>,
    pub dpp: Option<Dpp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fields {
    Sop { dst: Option<Operand>, src: Vec<Operand>, imm: Option<u16> },
    Sopp { imm: u16 },
    Smem { data: Option<Operand>, base: Operand, offset: i32, soffset: Operand, cache: Cache },
    Valu(Valu),
    Vintrp { dst: Operand, src: Operand, attr: Operand },
    Ds {
        dst: Option<Operand>,
        addr: Option<Operand>,
        data: Vec<Operand>,
        offset0: u8,
        offset1: u8,
        gds: bool,
    },
    Buffer {
        data: Option<Operand>,
        addr: Operand,
        rsrc: Operand,
        soffset: Operand,
        offset: u16,
        offen: bool,
        idxen: bool,
        format: Option<u8>,
        lds: bool,
        tfe: bool,
        cache: Cache,
    },
    Image {
        data: Operand,
        addr: Vec<Operand>,
        rsrc: Operand,
        sampler: Option<Operand>,
        dmask: u8,
        dim: u8,
        unorm: bool,
        r128: bool,
        a16: bool,
        d16: bool,
        tfe: bool,
        lwe: bool,
        cache: Cache,
    },
    Flat {
        dst: Option<Operand>,
        addr: Option<Operand>,
        data: Option<Operand>,
        saddr: Option<Operand>,
        offset: i16,
        lds: bool,
        cache: Cache,
    },
    Exp { target: u8, src: [Option<Operand>; 4], compr: bool, done: bool, vm: bool },
}

impl Instruction {
    pub fn fields(&self, wave64: bool) -> Fields {
        let entry = isa::lookup(self.encoding, self.opcode);
        let name = entry.map_or("", |e| e.name);
        let lanes = if wave64 { 2 } else { 1 };
        match self.encoding {
            Encoding::Sop2 | Encoding::Sop1 | Encoding::Sopc => alu::scalar(self, name, entry),
            Encoding::Sopk => alu::scalar_immediate(self, name),
            Encoding::Sopp => Fields::Sopp { imm: self.word(0) as u16 },
            Encoding::Vop1 | Encoding::Vop2 | Encoding::Vopc => {
                Fields::Valu(alu::vector_short(self, name, entry, lanes))
            }
            Encoding::Vop3 | Encoding::Vop3p => {
                Fields::Valu(alu::vector_long(self, name, entry, lanes))
            }
            Encoding::Vintrp => alu::interpolation(self, name),
            Encoding::Smem => memory::scalar(self, name, entry),
            Encoding::Ds => memory::shared(self, name, entry),
            Encoding::Mubuf | Encoding::Mtbuf => memory::buffer(self, entry),
            Encoding::Mimg => memory::image(self, name),
            Encoding::Flat | Encoding::Global | Encoding::Scratch => {
                memory::flat(self, name, entry)
            }
            Encoding::Exp => memory::export(self),
        }
    }
}

fn sreg(code: u32, dwords: u8) -> Operand {
    Operand::Scalar { code: code as u8, dwords }
}

fn vreg(reg: u32, dwords: u8) -> Operand {
    Operand::Vector { reg: reg as u8, dwords }
}

fn source(code: u32, dwords: u8, literal: u32) -> Operand {
    match code {
        0..=127 => sreg(code, dwords),
        255 => Operand::Literal(literal),
        256.. => vreg(code - 256, dwords),
        _ => Operand::Const(code as u8),
    }
}

fn type_width(token: &str) -> u8 {
    1 + u8::from(matches!(token, "b64" | "u64" | "i64" | "f64"))
}

fn last_token(name: &str) -> &str {
    name.rsplit('_').next().unwrap_or(name)
}

fn alu_widths(entry: Option<&isa::Opcode>, name: &str) -> [u8; 4] {
    let suffix = type_width(last_token(name));
    entry.map_or([0; 4], |e| e.widths).map(|w| if w == 0 { suffix } else { w })
}

pub(super) fn ds_pair(name: &str) -> bool {
    name.split('_')
        .any(|t| t.starts_with("read2") || t.starts_with("write2") || t.starts_with("wrxchg2"))
}

fn moved(entry: Option<&isa::Opcode>) -> (u8, u8) {
    let [returned, data, ..] = entry.map_or([0; 4], |e| e.widths);
    (returned.max(1), data.max(1))
}

fn moves_nothing(entry: Option<&isa::Opcode>) -> bool {
    entry.is_some_and(|e| e.widths == [0; 4])
}
