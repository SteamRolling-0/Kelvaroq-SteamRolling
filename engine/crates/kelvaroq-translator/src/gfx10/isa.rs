// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod memory;
mod scalar;
mod values;
mod vector;

pub(super) use values::{EXPORT_TARGETS, GS_OPERATIONS, HARDWARE_REGISTERS, MESSAGES, OPERAND_CODES};

use super::Encoding;

pub(super) struct Opcode {
    code: u16,
    pub(super) name: &'static str,
    pub(super) widths: [u8; 4],
    pub(super) sources: u8,
    pub(super) carry_out: bool,
}

const fn op(code: u16, name: &'static str) -> Opcode {
    Opcode { code, name, widths: [0; 4], sources: 0, carry_out: false }
}

const fn mem(code: u16, name: &'static str, returned: u8, data: u8) -> Opcode {
    Opcode { code, name, widths: [returned, data, 0, 0], sources: 0, carry_out: false }
}

const fn alu(
    code: u16,
    name: &'static str,
    widths: [u8; 4],
    sources: u8,
    carry_out: bool,
) -> Opcode {
    Opcode { code, name, widths, sources, carry_out }
}

type Table<const N: usize> = [Option<&'static Opcode>; N];

const fn spread<const N: usize>(list: &'static [Opcode]) -> Table<N> {
    let mut table: Table<N> = [None; N];
    let mut i = 0;
    while i < list.len() {
        let entry = &list[i];
        assert!(table[entry.code as usize].is_none(), "an opcode named twice");
        table[entry.code as usize] = Some(entry);
        i += 1;
    }
    table
}

static SOP2: Table<128> = spread(scalar::SOP2);
static SOPK: Table<32> = spread(scalar::SOPK);
static SOP1: Table<256> = spread(scalar::SOP1);
static SOPC: Table<128> = spread(scalar::SOPC);
static SOPP: Table<128> = spread(scalar::SOPP);
static SMEM: Table<256> = spread(scalar::SMEM);
static VOP2: Table<64> = spread(vector::VOP2);
static VOP1: Table<256> = spread(vector::VOP1);
static VOPC: Table<256> = spread(vector::VOPC);
static VOP3: Table<1024> = spread(vector::VOP3);
static VOP3P: Table<128> = spread(vector::VOP3P);
static VINTRP: Table<4> = spread(vector::VINTRP);
static DS: Table<256> = spread(memory::DS);
static MUBUF: Table<256> = spread(memory::MUBUF);
static MTBUF: Table<16> = spread(memory::MTBUF);
static MIMG: Table<256> = spread(memory::MIMG);
static FLAT: Table<128> = spread(memory::FLAT);
static GLOBAL: Table<128> = spread(memory::GLOBAL);
static SCRATCH: Table<128> = spread(memory::SCRATCH);

static EXP: Opcode = op(0, "exp");

pub(super) fn lookup(encoding: Encoding, opcode: u16) -> Option<&'static Opcode> {
    let table: &[Option<&'static Opcode>] = match encoding {
        Encoding::Sop2 => &SOP2,
        Encoding::Sopk => &SOPK,
        Encoding::Sop1 => &SOP1,
        Encoding::Sopc => &SOPC,
        Encoding::Sopp => &SOPP,
        Encoding::Smem => &SMEM,
        Encoding::Vop2 => &VOP2,
        Encoding::Vop1 => &VOP1,
        Encoding::Vopc => &VOPC,
        Encoding::Vop3 => &VOP3,
        Encoding::Vop3p => &VOP3P,
        Encoding::Vintrp => &VINTRP,
        Encoding::Ds => &DS,
        Encoding::Mubuf => &MUBUF,
        Encoding::Mtbuf => &MTBUF,
        Encoding::Mimg => &MIMG,
        Encoding::Exp => return Some(&EXP),
        Encoding::Flat => &FLAT,
        Encoding::Global => &GLOBAL,
        Encoding::Scratch => &SCRATCH,
    };
    table.get(usize::from(opcode)).copied().flatten()
}
