// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;

use super::{Encoding, Instruction, bits};
use crate::ShaderError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    Next,
    Stop,
    Jump(usize),
    Branch(usize),
}

const FAR_JUMP_REACH: usize = 4;

const LITERAL: u32 = 0xFF;

fn fail(offset: usize, reason: &'static str) -> ShaderError {
    ShaderError::Isa { offset, reason }
}

pub fn decode(code: &[u8]) -> Result<Vec<Instruction>, ShaderError> {
    if !code.len().is_multiple_of(4) {
        return Err(fail(code.len(), "code size is not a multiple of 4"));
    }
    let mut found: BTreeMap<usize, Instruction> = BTreeMap::new();
    let mut pending = vec![0usize];
    while let Some(start) = pending.pop() {
        let mut at = start;
        while !found.contains_key(&at) {
            let inst = read(code, at)?;
            let flow = control(&inst, code.len(), |x| found.range(..x).next_back().map(|e| e.1))?;
            let next = inst.end();
            found.insert(at, inst);
            match flow {
                Flow::Next => at = next,
                Flow::Stop => break,
                Flow::Jump(target) => at = target,
                Flow::Branch(target) => {
                    pending.push(target);
                    at = next;
                }
            }
        }
    }
    let list: Vec<Instruction> = found.into_values().collect();
    if let Some(pair) = list.windows(2).find(|pair| pair[0].end() > pair[1].offset) {
        return Err(fail(pair[1].offset, "a branch lands inside an instruction"));
    }
    Ok(list)
}

pub(crate) fn control<'a>(
    inst: &Instruction,
    len: usize,
    before: impl Fn(usize) -> Option<&'a Instruction>,
) -> Result<Flow, ShaderError> {
    let name = inst.name().unwrap_or("");
    let relative = |make: fn(usize) -> Flow| {
        let next = inst.offset as i64 + 4 * inst.words.len() as i64;
        let target = next + 4 * i64::from(inst.word(0) as u16 as i16);
        within(target, len)
            .map(make)
            .ok_or_else(|| fail(inst.offset, "branch target outside the code"))
    };
    match inst.encoding {
        Encoding::Sopp => match name {
            "s_endpgm" | "s_endpgm_saved" | "s_endpgm_ordered_ps_done" | "s_code_end" => {
                Ok(Flow::Stop)
            }
            "s_branch" => relative(Flow::Jump),
            _ if name.starts_with("s_cbranch_") => relative(Flow::Branch),
            _ => Ok(Flow::Next),
        },
        Encoding::Sopk if name == "s_call_b64" => relative(Flow::Branch),
        Encoding::Sop1 if name == "s_setpc_b64" => far_jump(inst, len, before),
        _ => Ok(Flow::Next),
    }
}

fn within(target: i64, len: usize) -> Option<usize> {
    usize::try_from(target).ok().filter(|&t| t < len)
}

fn far_jump<'a>(
    setpc: &Instruction,
    len: usize,
    before: impl Fn(usize) -> Option<&'a Instruction>,
) -> Result<Flow, ShaderError> {
    let register = bits(setpc.word(0), 0, 7);
    let mut displacement: Option<i64> = None;
    let mut at = setpc.offset;
    for _ in 0..FAR_JUMP_REACH {
        let Some(previous) = before(at).filter(|p| p.end() == at) else {
            break;
        };
        let w0 = previous.word(0);
        let dst = bits(w0, 16, 22);
        match (previous.encoding, previous.name()) {
            (Encoding::Sop2, Some(add @ ("s_add_u32" | "s_sub_u32")))
                if dst == register
                    && bits(w0, 0, 7) == register
                    && bits(w0, 8, 15) == LITERAL
                    && displacement.is_none() =>
            {
                let literal = i64::from(previous.word(1) as i32);
                displacement = Some(if add == "s_sub_u32" { -literal } else { literal });
            }
            (Encoding::Sop1, Some("s_getpc_b64")) if dst == register => {
                let Some(displacement) = displacement else {
                    return Ok(Flow::Stop);
                };
                let target = previous.offset as i64 + 4 + displacement;
                return within(target, len)
                    .map(Flow::Jump)
                    .ok_or_else(|| fail(setpc.offset, "far jump target outside the code"));
            }
            _ => {}
        }
        at = previous.offset;
    }
    Ok(Flow::Stop)
}

fn read(code: &[u8], at: usize) -> Result<Instruction, ShaderError> {
    let dword = |index: usize| {
        let start = at.checked_add(4 * index)?;
        let bytes = code.get(start..start.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let past_end = || fail(at, "instruction runs past the end of the code");
    let w0 = dword(0).ok_or_else(past_end)?;
    let Some((encoding, mut opcode)) = identify(w0) else {
        let reason = if bits(w0, 26, 31) == 0b11_0111 {
            "reserved FLAT segment"
        } else {
            "unknown encoding"
        };
        return Err(fail(at, reason));
    };
    if encoding == Encoding::Mtbuf {
        opcode |= bits(dword(1).ok_or_else(past_end)?, 21, 21) << 3;
    }
    let mut inst = Instruction { offset: at, encoding, opcode: opcode as u16, words: vec![w0] };
    let extra = match encoding {
        Encoding::Vop3 | Encoding::Vop3p => {
            let w1 = dword(1).ok_or_else(past_end)?;
            1 + usize::from((0..3).any(|i| bits(w1, 9 * i, 9 * i + 8) == LITERAL))
        }
        _ => extra_dwords(&inst),
    };
    for index in 1..=extra {
        inst.words.push(dword(index).ok_or_else(past_end)?);
    }
    Ok(inst)
}

fn identify(w0: u32) -> Option<(Encoding, u32)> {
    use Encoding::*;
    let field = |low: u32, width: u32| bits(w0, low, low + width - 1);
    Some(match bits(w0, 25, 31) {
        0b011_1111 => (Vop1, field(9, 8)),
        0b011_1110 => (Vopc, field(17, 8)),
        _ if !super::bit(w0, 31) => (Vop2, field(25, 6)),
        _ => match bits(w0, 23, 31) {
            0b1_0111_1101 => (Sop1, field(8, 8)),
            0b1_0111_1110 => (Sopc, field(16, 7)),
            0b1_0111_1111 => (Sopp, field(16, 7)),
            _ if bits(w0, 28, 31) == 0b1011 => (Sopk, field(23, 5)),
            _ if bits(w0, 30, 31) == 0b10 => (Sop2, field(23, 7)),
            _ => match bits(w0, 26, 31) {
                0b11_0010 => (Vintrp, field(16, 2)),
                0b11_0011 => (Vop3p, field(16, 7)),
                0b11_0101 => (Vop3, field(16, 10)),
                0b11_0110 => (Ds, field(18, 8)),
                0b11_0111 => {
                    let segment = [Flat, Scratch, Global].get(field(14, 2) as usize)?;
                    (*segment, field(18, 7))
                }
                0b11_1000 => (Mubuf, field(18, 7) | field(25, 1) << 7),
                0b11_1010 => (Mtbuf, field(16, 3)),
                0b11_1100 => (Mimg, field(18, 7) | field(0, 1) << 7),
                0b11_1101 => (Smem, field(18, 8)),
                0b11_1110 => (Exp, 0),
                _ => return None,
            },
        },
    })
}

fn extra_dwords(inst: &Instruction) -> usize {
    let w0 = inst.word(0);
    let name = inst.name().unwrap_or("");
    let literal = |low: u32| usize::from(bits(w0, low, low + 7) == LITERAL);
    let extension = || usize::from(matches!(bits(w0, 0, 8), 0xFF | 0xF9 | 0xFA | 0xE9 | 0xEA));
    match inst.encoding {
        Encoding::Vop1 | Encoding::Vopc => extension(),
        Encoding::Vop2 => {
            let constant = matches!(
                name,
                "v_madmk_f32"
                    | "v_madak_f32"
                    | "v_fmamk_f32"
                    | "v_fmaak_f32"
                    | "v_madmk_f16"
                    | "v_madak_f16"
                    | "v_fmamk_f16"
                    | "v_fmaak_f16"
            );
            extension().max(usize::from(constant))
        }
        Encoding::Sop1 => literal(0),
        Encoding::Sop2 | Encoding::Sopc => literal(0).max(literal(8)),
        Encoding::Sopk => usize::from(name == "s_setreg_imm32_b32"),
        Encoding::Sopp | Encoding::Vintrp => 0,
        Encoding::Mimg => 1 + bits(w0, 1, 2) as usize,
        _ => 1,
    }
}
