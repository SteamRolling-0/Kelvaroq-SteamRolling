// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;

use crate::console_insn::state::{ARITHMETIC_FLAGS, compare_flags, extract_field, gpr, insert_field, set_xmm, xmm};
use crate::console_rewrite::trapped;

const MOST: usize = 32;
const PAGE: u64 = 0x1000;
const ROOM_FOR_CLWB: usize = 15;

pub(super) fn finish(context: &mut CONTEXT) -> bool {
    let rip = context.Rip;
    let mut bytes = [0u8; MOST];
    let n = match trapped(rip) {
        Some(original) => {
            bytes.copy_from_slice(&original[..MOST]);
            MOST
        }
        None => {
            let n = MOST.min((PAGE - (rip & (PAGE - 1))) as usize);
            unsafe { std::ptr::copy_nonoverlapping(rip as *const u8, bytes.as_mut_ptr(), n) };
            n
        }
    };
    let code = &bytes[..n];
    let len = match code {
        [0x0F, 0x01, 0xFC, ..] => {
            unsafe { ((context.Rax & !63) as *mut u8).write_bytes(0, 64) };
            3
        }
        [0x0F, 0x01, 0xFA, ..] => 3,
        [0x0F, 0x01, 0xFB, ..] => {
            std::thread::yield_now();
            3
        }
        _ => {
            let found = write_back_loop(code, context)
                .or_else(|| if n >= ROOM_FOR_CLWB { lone_clwb(code) } else { None })
                .or_else(|| sse4a(code, context));
            match found {
                Some(len) => len,
                None => return false,
            }
        }
    };
    context.Rip = rip.wrapping_add(len);
    true
}

fn write_back_loop(code: &[u8], context: &mut CONTEXT) -> Option<u64> {
    let (high_base, rest) = match code {
        [0x66, rex @ (0x40 | 0x41), rest @ ..] => (rex & 1, rest),
        [0x66, rest @ ..] => (0, rest),
        _ => return None,
    };
    let &[0x0F, 0xAE, modrm, add_rex, 0x83, add_modrm, 0x40, cmp_rex, 0x39, cmp_modrm, 0x76, back, ..] = rest else {
        return None;
    };
    if modrm >> 6 != 0 || (modrm >> 3) & 7 != 6 || matches!(modrm & 7, 4 | 5) {
        return None;
    }
    let base = (modrm & 7) | (high_base << 3);
    if add_rex != (0x48 | (base >> 3)) || add_modrm != (0xC0 | (base & 7)) {
        return None;
    }
    let compared = (cmp_modrm & 7) | ((cmp_rex & 1) << 3);
    if !(0x48..=0x4F).contains(&cmp_rex) || cmp_modrm >> 6 != 3 || compared != base {
        return None;
    }
    let limit = ((cmp_modrm >> 3) & 7) | (((cmp_rex >> 2) & 1) << 3);
    let len = (code.len() - rest.len() + 12) as u64;
    if i64::from(back as i8) != -(len as i64) || limit == base {
        return None;
    }
    let (from, to) = (*gpr(context, base), *gpr(context, limit));
    let end = if from <= to { from.wrapping_add(((to - from) / 64 + 1).wrapping_mul(64)) } else { from.wrapping_add(64) };
    *gpr(context, base) = end;
    context.EFlags = (context.EFlags & !ARITHMETIC_FLAGS) | compare_flags(end, to);
    Some(len)
}

fn lone_clwb(code: &[u8]) -> Option<u64> {
    let (prefixes, rest) = match code {
        [0x66, rex, rest @ ..] if rex & 0xF0 == 0x40 => (2, rest),
        [0x66, rest @ ..] => (1, rest),
        _ => return None,
    };
    let &[0x0F, 0xAE, modrm, sib, ..] = rest else { return None };
    let (mode, rm) = (modrm >> 6, modrm & 7);
    if mode == 3 || (modrm >> 3) & 7 != 6 {
        return None;
    }
    let with_sib = rm == 4;
    let displacement = match mode {
        0 if rm == 5 || (with_sib && sib & 7 == 5) => 4,
        1 => 1,
        2 => 4,
        _ => 0,
    };
    Some(prefixes + 3 + u64::from(with_sib) + displacement)
}

fn sse4a(code: &[u8], context: &mut CONTEXT) -> Option<u64> {
    let (prefix, rex, rest) = match code {
        [prefix @ (0x66 | 0xF2), rex, rest @ ..] if rex & 0xF0 == 0x40 => (*prefix, *rex, rest),
        [prefix @ (0x66 | 0xF2), rest @ ..] => (*prefix, 0, rest),
        _ => return None,
    };
    let &[0x0F, opcode @ (0x78 | 0x79), modrm, ref tail @ ..] = rest else { return None };
    if modrm >> 6 != 3 {
        return None;
    }
    let reg = (modrm >> 3) & 7;
    let dst = reg | (((rex >> 2) & 1) << 3);
    let src = (modrm & 7) | ((rex & 1) << 3);
    let extract = prefix == 0x66;
    let head = (code.len() - rest.len() + 3) as u64;
    let (length, index, len) = if opcode == 0x78 {
        let &[length, index, ..] = tail else { return None };
        if extract && reg != 0 {
            return None;
        }
        (length, index, head + 2)
    } else {
        let (low, high) = xmm(context, src);
        let word = if extract { low } else { high };
        ((word & 63) as u8, ((word >> 8) & 63) as u8, head)
    };
    if extract {
        let target = if opcode == 0x78 { src } else { dst };
        let (low, high) = xmm(context, target);
        set_xmm(context, target, extract_field(low, length, index), high);
    } else {
        let (low, high) = xmm(context, dst);
        let inserted = insert_field(low, xmm(context, src).0, length, index);
        set_xmm(context, dst, inserted, high);
    }
    Some(len)
}
