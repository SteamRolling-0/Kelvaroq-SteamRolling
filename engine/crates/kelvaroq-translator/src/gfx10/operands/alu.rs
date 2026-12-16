// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{EXEC, VCC, alu_widths, source, sreg, vreg};
use crate::gfx10::isa::Opcode;
use crate::gfx10::{Dpp, Encoding, Fields, Instruction, Operand, Sdwa, Valu, bit, bits};

const SDWA: u32 = 0xF9;
const DPP16: u32 = 0xFA;
const DPP8: u32 = 0xE9;
const DPP8_FI: u32 = 0xEA;

pub(super) fn scalar(inst: &Instruction, name: &str, entry: Option<&Opcode>) -> Fields {
    let (w0, literal) = (inst.word(0), inst.word(1));
    let [d, a, b, _] = alu_widths(entry, name);
    let sdst = sreg(bits(w0, 16, 22), d);
    let ssrc0 = source(bits(w0, 0, 7), a, literal);
    let ssrc1 = source(bits(w0, 8, 15), b, literal);
    let (dst, src) = match inst.encoding {
        Encoding::Sop2 => (Some(sdst), vec![ssrc0, ssrc1]),
        Encoding::Sopc => (None, vec![ssrc0, ssrc1]),
        _ => match name {
            "s_getpc_b64" => (Some(sdst), Vec::new()),
            "s_setpc_b64" | "s_rfe_b64" => (None, vec![ssrc0]),
            _ => (Some(sdst), vec![ssrc0]),
        },
    };
    Fields::Sop { dst, src, imm: None }
}

pub(super) fn scalar_immediate(inst: &Instruction, name: &str) -> Fields {
    let w0 = inst.word(0);
    let sdst = sreg(bits(w0, 16, 22), 1 + u8::from(name == "s_call_b64"));
    let (dst, src) = match name {
        "s_setreg_imm32_b32" => (None, vec![Operand::Literal(inst.word(1))]),
        "s_version" => (None, Vec::new()),
        "s_setreg_b32" => (None, vec![sdst]),
        _ if name.starts_with("s_cmpk_") || name.starts_with("s_waitcnt_") => (None, vec![sdst]),
        _ => (Some(sdst), Vec::new()),
    };
    Fields::Sop { dst, src, imm: Some(bits(w0, 0, 15) as u16) }
}

pub(super) fn vector_short(
    inst: &Instruction,
    name: &str,
    entry: Option<&Opcode>,
    lanes: u8,
) -> Valu {
    if has_no_operands(name) {
        return Valu::default();
    }
    let [dn, s0n, s1n, _] = alu_widths(entry, name);
    let (w0, ext) = (inst.word(0), inst.word(1));
    let mut v = Valu::default();
    let mut code0 = bits(w0, 0, 8);
    let vsrc1 = 256 + bits(w0, 9, 16);
    let mut code1 = vsrc1;
    let mut mask_dst = None;
    match code0 {
        SDWA => {
            code0 = bits(ext, 0, 7) + if bit(ext, 23) { 0 } else { 256 };
            if bit(ext, 31) {
                code1 = vsrc1 - 256;
            }
            v.neg = pair(ext, 20, 28);
            v.abs = pair(ext, 21, 29);
            let mut sdwa = Sdwa {
                dst_sel: bits(ext, 8, 10) as u8,
                dst_unused: bits(ext, 11, 12) as u8,
                src_sel: [bits(ext, 16, 18) as u8, bits(ext, 24, 26) as u8],
                sext: pair(ext, 19, 27),
            };
            if inst.encoding == Encoding::Vopc {
                if bit(ext, 15) {
                    mask_dst = Some(sreg(bits(ext, 8, 14), lanes));
                }
                (sdwa.dst_sel, sdwa.dst_unused) = (6, 0);
            } else {
                v.clamp = bit(ext, 13);
                v.omod = bits(ext, 14, 15) as u8;
            }
            v.sdwa = Some(sdwa);
        }
        DPP16 => {
            code0 = 256 + bits(ext, 0, 7);
            v.neg = pair(ext, 20, 22);
            v.abs = pair(ext, 21, 23);
            v.dpp = Some(Dpp::Row {
                ctrl: bits(ext, 8, 16) as u16,
                row_mask: bits(ext, 28, 31) as u8,
                bank_mask: bits(ext, 24, 27) as u8,
                bound_ctrl: bit(ext, 19),
                fi: bit(ext, 18),
            });
        }
        DPP8 | DPP8_FI => {
            v.dpp = Some(Dpp::Lanes { sel: bits(ext, 8, 31), fi: code0 == DPP8_FI });
            code0 = 256 + bits(ext, 0, 7);
        }
        _ => {}
    }
    let src0 = source(code0, s0n, ext);
    let src1 = source(code1, s1n, ext);
    let vcc = sreg(u32::from(VCC), lanes);
    match inst.encoding {
        Encoding::Vopc => {
            let implicit = if name.starts_with("v_cmpx") { EXEC } else { VCC };
            v.dst = Some(mask_dst.unwrap_or_else(|| sreg(u32::from(implicit), lanes)));
            v.src = vec![src0, src1];
        }
        Encoding::Vop1 => {
            v.dst = Some(destination(bits(w0, 17, 24), dn, name));
            v.src = vec![src0];
        }
        _ => {
            v.dst = Some(vreg(bits(w0, 17, 24), dn));
            let constant = Operand::Literal(ext);
            v.src = if name.ends_with("mk_f32") || name.ends_with("mk_f16") {
                vec![src0, constant, src1]
            } else if name.ends_with("ak_f32") || name.ends_with("ak_f16") {
                vec![src0, src1, constant]
            } else {
                vec![src0, src1]
            };
            if reads_carry(name) {
                v.src.push(vcc);
            }
            if name.ends_with("_co_ci_u32") {
                v.carry = Some(vcc);
            }
        }
    }
    v
}

pub(super) fn vector_long(
    inst: &Instruction,
    name: &str,
    entry: Option<&Opcode>,
    lanes: u8,
) -> Valu {
    if has_no_operands(name) {
        return Valu::default();
    }
    let [dn, s0n, s1n, s2n] = alu_widths(entry, name);
    let (w0, w1, literal) = (inst.word(0), inst.word(1), inst.word(2));
    let packed = inst.encoding == Encoding::Vop3p;
    let carry_in = reads_carry(name);
    let listed = entry.map_or(0, |e| e.sources);
    let own = if listed == 0 { 3 } else { listed };
    let count = match inst.opcode {
        _ if packed => own,
        0x000..=0x0FF => 2,
        0x100..=0x13F => 2 + u8::from(carry_in),
        0x180..=0x1FF => 1,
        _ => own,
    };
    let widths = [s0n, s1n, s2n];
    let src = (0..u32::from(count))
        .map(|i| {
            let code = bits(w1, 9 * i, 9 * i + 8);
            if i == 0 && name.starts_with("v_interp_") {
                Operand::Attr {
                    index: bits(code, 0, 5) as u8,
                    chan: bits(code, 6, 7) as u8,
                    high: bit(code, 8),
                }
            } else if i == 2 && carry_in {
                source(code, lanes, literal)
            } else {
                source(code, widths[i as usize], literal)
            }
        })
        .collect();
    let mut v = Valu { src, clamp: bit(w0, 15), neg: bits(w1, 29, 31) as u8, ..Valu::default() };
    if packed {
        v.neg_hi = bits(w0, 8, 10) as u8;
        v.opsel = bits(w0, 11, 13) as u8;
        v.opsel_hi = (bits(w1, 27, 28) | bits(w0, 14, 14) << 2) as u8;
    } else {
        v.omod = bits(w1, 27, 28) as u8;
        if entry.is_some_and(|e| e.carry_out) {
            v.carry = Some(sreg(bits(w0, 8, 14), lanes));
        } else {
            v.abs = bits(w0, 8, 10) as u8;
            v.opsel = bits(w0, 11, 14) as u8;
        }
    }
    let compare = !packed && inst.opcode < 0x100;
    v.dst = Some(if compare {
        sreg(bits(w0, 0, 7), lanes)
    } else {
        destination(bits(w0, 0, 7), dn, name)
    });
    v
}

pub(super) fn interpolation(inst: &Instruction, name: &str) -> Fields {
    let w0 = inst.word(0);
    let vsrc = bits(w0, 0, 7);
    let src = if name == "v_interp_mov_f32" {
        Operand::Const(vsrc as u8)
    } else {
        vreg(vsrc, 1)
    };
    Fields::Vintrp {
        dst: vreg(bits(w0, 18, 25), 1),
        src,
        attr: Operand::Attr {
            index: bits(w0, 10, 15) as u8,
            chan: bits(w0, 8, 9) as u8,
            high: false,
        },
    }
}

fn has_no_operands(name: &str) -> bool {
    matches!(name, "v_nop" | "v_pipeflush" | "v_clrexcp")
}

fn reads_carry(name: &str) -> bool {
    name.ends_with("_co_ci_u32") || name == "v_cndmask_b32"
}

fn destination(field: u32, dwords: u8, name: &str) -> Operand {
    if matches!(name, "v_readlane_b32" | "v_readfirstlane_b32") {
        sreg(field, 1)
    } else {
        vreg(field, dwords)
    }
}

fn pair(word: u32, low: u32, high: u32) -> u8 {
    (bits(word, low, low) | bits(word, high, high) << 1) as u8
}
