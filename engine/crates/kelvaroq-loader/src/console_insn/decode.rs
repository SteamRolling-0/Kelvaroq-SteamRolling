// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use iced_x86::{Code, Decoder, DecoderError, DecoderOptions, Instruction, OpKind, Register};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Control {
    Fixed { length: u8, index: u8 },
    Low(u8),
    High(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Clzero { mask: u64 },
    ZeroLoop { limit: u8, after: u64 },
    Rdpru,
    Rdpid { register: u8 },
    Monitorx,
    Mwaitx,
    Clwb { simple: bool },
    JumpOverClwb,
    Extrq { register: u8, control: Control },
    Insertq { target: u8, source: u8, control: Control },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Reading {
    pub op: Option<Op>,
    pub len: u64,
    pub cut: bool,
}

struct Cut;

pub(super) fn read(bytes: &[u8], rip: u64) -> Reading {
    let mut decoder = Decoder::with_ip(64, bytes, rip, DecoderOptions::NONE);
    let first = match next(&mut decoder) {
        Ok(instruction) => instruction,
        Err(Cut) => return Reading { op: None, len: 0, cut: true },
    };
    let len = first.len() as u64;
    let mut cut = false;
    let op = match first.code() {
        Code::Clzeroq => Some(match zeroing_loop(&mut decoder, rip) {
            Ok(found) => found.unwrap_or(Op::Clzero { mask: u64::MAX }),
            Err(Cut) => {
                cut = true;
                Op::Clzero { mask: u64::MAX }
            }
        }),
        Code::Clzerod => Some(Op::Clzero { mask: u64::from(u32::MAX) }),
        Code::Rdpru => Some(Op::Rdpru),
        Code::Rdpid_r64 => Some(Op::Rdpid { register: number(first.op0_register()) }),
        Code::Monitorxq | Code::Monitorxd => Some(Op::Monitorx),
        Code::Mwaitx => Some(Op::Mwaitx),
        Code::Clwb_m8 => Some(Op::Clwb { simple: plain_clwb(bytes) }),
        Code::Jmp_rel8_64 if len == 2 && (4..=15).contains(&first.near_branch_target().wrapping_sub(rip)) => {
            Some(Op::JumpOverClwb)
        }
        Code::Extrq_xmm_imm8_imm8 => Some(Op::Extrq { register: number(first.op0_register()), control: fixed(&first) }),
        Code::Extrq_xmm_xmm => Some(Op::Extrq {
            register: number(first.op0_register()),
            control: Control::Low(number(first.op1_register())),
        }),
        Code::Insertq_xmm_xmm_imm8_imm8 => Some(Op::Insertq {
            target: number(first.op0_register()),
            source: number(first.op1_register()),
            control: fixed(&first),
        }),
        Code::Insertq_xmm_xmm => {
            let source = number(first.op1_register());
            Some(Op::Insertq { target: number(first.op0_register()), source, control: Control::High(source) })
        }
        _ => None,
    };
    Reading { op, len, cut }
}

fn next(decoder: &mut Decoder<'_>) -> Result<Instruction, Cut> {
    let instruction = decoder.decode();
    match decoder.last_error() {
        DecoderError::NoMoreBytes if instruction.is_invalid() => Err(Cut),
        _ => Ok(instruction),
    }
}

fn zeroing_loop(decoder: &mut Decoder<'_>, rip: u64) -> Result<Option<Op>, Cut> {
    let step = next(decoder)?;
    let steps_a_line = matches!(step.code(), Code::Add_rm64_imm8 | Code::Add_rm64_imm32 | Code::Add_RAX_imm32)
        && step.op0_kind() == OpKind::Register
        && step.op0_register() == Register::RAX
        && step.immediate(1) == 64;
    if !steps_a_line {
        return Ok(None);
    }
    let compare = next(decoder)?;
    let limit = compare.op1_register();
    let compares_rax = matches!(compare.code(), Code::Cmp_rm64_r64 | Code::Cmp_r64_rm64)
        && compare.op0_kind() == OpKind::Register
        && compare.op1_kind() == OpKind::Register
        && compare.op0_register() == Register::RAX
        && limit.is_gpr64()
        && limit != Register::RAX;
    if !compares_rax {
        return Ok(None);
    }
    let back = next(decoder)?;
    let loops = matches!(back.code(), Code::Jb_rel8_64 | Code::Jb_rel32_64) && back.near_branch_target() == rip;
    Ok(loops.then(|| Op::ZeroLoop { limit: number(limit), after: back.next_ip() }))
}

fn plain_clwb(bytes: &[u8]) -> bool {
    match bytes {
        [0x66, 0x0F, 0xAE, ..] => true,
        [0x66, rex, 0x0F, 0xAE, ..] => rex & 0xF0 == 0x40,
        _ => false,
    }
}

fn fixed(instruction: &Instruction) -> Control {
    Control::Fixed { length: instruction.immediate8(), index: instruction.immediate8_2nd() }
}

fn number(register: Register) -> u8 {
    register.number() as u8
}
