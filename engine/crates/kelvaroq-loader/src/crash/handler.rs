// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;

use windows_sys::Win32::Foundation::{
    EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO,
    EXCEPTION_PRIV_INSTRUCTION,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::Memory::{MEM_FREE, MEM_RESERVE};

use super::describe::{module_of, region_at};
use super::{MSVC_THROW_CODE, MSVC_THROW_MAGIC, describe_memory, describe_throw, dump_instruction_bytes, journal, locate};

const EXECUTE: usize = 8;
const BLOCK_WORDS: std::ops::RangeInclusive<usize> = 0x180..=0x1C8;

pub(super) fn install() {
    let _ = unsafe { AddVectoredExceptionHandler(0, Some(first_pass)) };
    let _ = unsafe { SetUnhandledExceptionFilter(Some(super::unhandled_filter)) };
}

pub(super) unsafe extern "system" fn first_pass(info: *mut EXCEPTION_POINTERS) -> i32 {
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    let code = record.ExceptionCode;
    if code == EXCEPTION_BREAKPOINT && record.ExceptionFlags == 0
        && super::frame_watch::resume(record.ExceptionAddress as usize, &mut context.Rip)
    {
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if code == EXCEPTION_ILLEGAL_INSTRUCTION
        && (crate::console_insn::emulate(context) || super::fallback::finish(context))
    {
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    let printed = [
        EXCEPTION_ACCESS_VIOLATION,
        EXCEPTION_ILLEGAL_INSTRUCTION,
        EXCEPTION_PRIV_INSTRUCTION,
        EXCEPTION_INT_DIVIDE_BY_ZERO,
        EXCEPTION_BREAKPOINT,
    ];
    if printed.contains(&code) {
        unsafe { print(info, "first-chance exception", false) };
    }
    if code == EXCEPTION_BREAKPOINT {
        super::last_words::leave(record.ExceptionAddress as usize);
    }
    let p = record.ExceptionInformation;
    if code == EXCEPTION_ACCESS_VIOLATION && record.NumberParameters >= 2 && p[0] == EXECUTE && no_code_at(p[1]) {
        unsafe { crate::report::wild_jump(info) };
    }
    EXCEPTION_CONTINUE_SEARCH
}

fn no_code_at(address: usize) -> bool {
    let unmapped = region_at(address).is_none_or(|region| matches!(region.State, MEM_FREE | MEM_RESERVE));
    unmapped || module_of(address).is_none()
}

/// # Safety
/// `info` is the exception being dispatched, on this thread.
pub(super) unsafe fn print(info: *const EXCEPTION_POINTERS, what: &str, logged: bool) {
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    let code = record.ExceptionCode as u32;
    let at = record.ExceptionAddress as usize;
    let p = &record.ExceptionInformation[..(record.NumberParameters as usize).min(15)];
    let detail = match record.ExceptionCode {
        EXCEPTION_ACCESS_VIOLATION if p.len() >= 2 => {
            let kind = match p[0] {
                0 => "read",
                1 => "write",
                _ => "execute",
            };
            let mut detail = format!(" ({kind} {:#x}: {})", p[1], describe_memory(p[1]));
            if p[0] != EXECUTE && super::crash_instruction_on() {
                let _ = write!(detail, " (code {})", unsafe { dump_instruction_bytes(at) });
            }
            detail
        }
        MSVC_THROW_CODE if p.len() >= 4 && p[0] == MSVC_THROW_MAGIC => format!(" (C++ {} thrown)", unsafe { describe_throw(p) }),
        EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION => format!(" (code {})", unsafe { dump_instruction_bytes(at) }),
        _ => String::new(),
    };

    let mut lines = vec![format!("Kelvaroq: {what} {code:#010x} at {}{detail}", locate(at))];
    lines.push(format!(
        "  rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x} rsp {:#x} rbp {:#x}",
        context.Rax, context.Rbx, context.Rcx, context.Rdx, context.Rsi, context.Rdi, context.Rsp, context.Rbp
    ));
    lines.push(format!(
        "  r8 {:#x} r9 {:#x} r10 {:#x} r11 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x}",
        context.R8, context.R9, context.R10, context.R11, context.R12, context.R13, context.R14, context.R15
    ));
    for (i, pc) in super::unwind::this_thread_stack(context).into_iter().enumerate() {
        lines.push(format!("  #{i:<2} {}", locate(pc as usize)));
    }
    if record.ExceptionCode == EXCEPTION_BREAKPOINT {
        lines.extend(title_block_lines());
    }

    for line in &lines {
        eprintln!("{line}");
    }
    if logged {
        let tail = journal::title_tail();
        eprint!("{tail}");
        journal::append(&format!("{}\n{tail}", lines.join("\n")));
    }
}

fn title_block_lines() -> Vec<String> {
    let Some(block) = crate::tls::this_thread_block() else {
        return Vec::new();
    };
    let mut words = String::new();
    for offset in BLOCK_WORDS.step_by(8) {
        let word = unsafe { ((block + offset) as *const u64).read_unaligned() };
        let _ = write!(words, "{}{word:#x}", if words.is_empty() { "" } else { " " });
    }
    let first = format!("  the title's thread-local block at {block:#x}, +0x180 to +0x1c8: {words}");
    std::iter::once(first).chain(watch_line()).collect()
}

#[cfg(feature = "diagnostics")]
fn watch_line() -> Option<String> {
    Some(crate::tls_watch::report_line())
}

#[cfg(not(feature = "diagnostics"))]
fn watch_line() -> Option<String> {
    None
}
