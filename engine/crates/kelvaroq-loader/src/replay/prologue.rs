// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction};

pub(super) struct Prologue {
    pub bytes: Vec<u8>,
    pub relative: Vec<usize>,
}

const JUMP: usize = 5;

pub(super) fn read(code: &[u8], start: usize) -> Option<Prologue> {
    let mut decoder = Decoder::with_ip(64, code, start as u64, DecoderOptions::NONE);
    let mut instruction = Instruction::default();
    let mut relative = Vec::new();
    let mut taken = 0;
    while taken < JUMP {
        decoder.decode_out(&mut instruction);
        if instruction.is_invalid() {
            return None;
        }
        let len = instruction.len();
        let near_call = len == 5 && code[taken] == 0xE8 && instruction.flow_control() == FlowControl::Call;
        if near_call {
            relative.push(taken + 1);
        } else if instruction.flow_control() != FlowControl::Next {
            return None;
        } else if instruction.is_ip_rel_memory_operand() {
            let offsets = decoder.get_constant_offsets(&instruction);
            if offsets.displacement_size() != 4 {
                return None;
            }
            relative.push(taken + offsets.displacement_offset());
        }
        taken += len;
    }
    let inside = start as u64 + 1..start as u64 + taken as u64;
    loop {
        decoder.decode_out(&mut instruction);
        if instruction.is_invalid() {
            break;
        }
        let branches =
            matches!(instruction.flow_control(), FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch);
        if branches && inside.contains(&instruction.near_branch_target()) {
            return None;
        }
    }
    Some(Prologue { bytes: code[..taken].to_vec(), relative })
}
