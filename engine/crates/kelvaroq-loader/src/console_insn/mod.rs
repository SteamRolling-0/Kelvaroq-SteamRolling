// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod census;
mod decode;
mod memory;
mod patch;
pub(crate) mod state;

use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;
use windows_sys::Win32::System::Threading::GetCurrentProcessorNumber;

use crate::console_rewrite::{TRAPPED_LEN, trapped};
use census::Kind;
use decode::{Control, Op, Reading};
use memory::PAGE;
use state::{ARITHMETIC_FLAGS, compare_flags, extract_field, gpr, insert_field, set_xmm, xmm};

const WINDOW: usize = 64;
const _: () = assert!(WINDOW == TRAPPED_LEN);

const LINES_PER_EXCEPTION: u64 = (1 << 30) / LINE;
const LINE: u64 = 64;
const FALLBACK_ROOM: u64 = 15;

pub(crate) fn start_census() {
    census::start();
}

pub(crate) fn emulate(context: &mut CONTEXT) -> bool {
    let rip = context.Rip;
    let (mut bytes, mut len) = window(rip, false);
    let mut reading = decode::read(&bytes[..len], rip);
    if reading.cut && len < WINDOW && memory::next_page_readable(rip) {
        (bytes, len) = window(rip, true);
        reading = decode::read(&bytes[..len], rip);
    }
    match carry_out(reading, context) {
        Some(kind) => {
            census::note(kind, rip);
            true
        }
        None => false,
    }
}

fn window(rip: u64, whole: bool) -> ([u8; WINDOW], usize) {
    if let Some(original) = trapped(rip) {
        return (*original, WINDOW);
    }
    let mut bytes = [0u8; WINDOW];
    let len = if whole { WINDOW } else { WINDOW.min((PAGE - (rip & (PAGE - 1))) as usize) };
    unsafe { std::ptr::copy_nonoverlapping(rip as *const u8, bytes.as_mut_ptr(), len) };
    (bytes, len)
}

fn carry_out(reading: Reading, context: &mut CONTEXT) -> Option<Kind> {
    let rip = context.Rip;
    let kind = match reading.op? {
        Op::Clzero { mask } => {
            let line = context.Rax & mask & !(LINE - 1);
            memory::writable_end(line as usize)?;
            unsafe { (line as *mut u8).write_bytes(0, LINE as usize) };
            Kind::Clzero
        }
        Op::ZeroLoop { limit, after } => return zeroing_loop(context, limit, after),
        Op::Rdpru => {
            let value = if context.Rcx as u32 <= 1 { census::ticks() as u64 } else { 0 };
            context.Rax = value & 0xFFFF_FFFF;
            context.Rdx = value >> 32;
            Kind::Rdpru
        }
        Op::Rdpid { register } => {
            *gpr(context, register) = u64::from(unsafe { GetCurrentProcessorNumber() });
            Kind::Rdpid
        }
        Op::Monitorx => Kind::Monitorx,
        Op::Mwaitx => {
            std::hint::spin_loop();
            Kind::Mwaitx
        }
        Op::Clwb { simple } => {
            let replaced = unsafe { patch::replace_with_jump(rip as usize, reading.len) };
            if !replaced && simple && PAGE - (rip & (PAGE - 1)) >= FALLBACK_ROOM {
                return None;
            }
            Kind::Clwb
        }
        Op::JumpOverClwb => return Some(Kind::JumpOverClwb),
        Op::Extrq { register, control } => {
            let (length, index) = field(context, control);
            let low = xmm(context, register).0;
            set_xmm(context, register, extract_field(low, length, index), 0);
            Kind::Extrq
        }
        Op::Insertq { target, source, control } => {
            let (length, index) = field(context, control);
            let low = insert_field(xmm(context, target).0, xmm(context, source).0, length, index);
            set_xmm(context, target, low, 0);
            Kind::Insertq
        }
    };
    context.Rip = rip.wrapping_add(reading.len);
    Some(kind)
}

fn field(context: &CONTEXT, control: Control) -> (u8, u8) {
    let word = match control {
        Control::Fixed { length, index } => return (length, index),
        Control::Low(register) => xmm(context, register).0,
        Control::High(register) => xmm(context, register).1,
    };
    ((word & 63) as u8, ((word >> 8) & 63) as u8)
}

fn zeroing_loop(context: &mut CONTEXT, limit_register: u8, after: u64) -> Option<Kind> {
    let limit = *gpr(context, limit_register);
    let mut rax = context.Rax;
    let mut passes = if rax < limit { (limit - rax).div_ceil(LINE) } else { 1 };
    let mut allowed = LINES_PER_EXCEPTION;
    let mut cleared = 0;
    while passes > 0 && allowed > 0 {
        let line = rax & !(LINE - 1);
        let Some(end) = memory::writable_end(line as usize) else { break };
        let lines = ((end as u64 - line) / LINE).min(passes).min(allowed);
        unsafe { (line as *mut u8).write_bytes(0, (lines * LINE) as usize) };
        rax = rax.wrapping_add(lines * LINE);
        passes -= lines;
        allowed -= lines;
        cleared += lines;
    }
    if cleared == 0 {
        return None;
    }
    census::zeroed(cleared * LINE);
    context.Rax = rax;
    context.EFlags = (context.EFlags & !ARITHMETIC_FLAGS) | compare_flags(rax, limit);
    if passes == 0 {
        context.Rip = after;
    }
    Some(Kind::ZeroLoop)
}
