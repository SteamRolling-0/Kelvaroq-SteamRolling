// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod emit;

use std::sync::Mutex;

use anyhow::{Context as _, anyhow, bail};

use emit::{Asm, R8, R9, R10, R11, RAX, RBX, RCX, RDX, RSP};

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

pub type Before = unsafe extern "C" fn(*mut Regs);
pub type After = unsafe extern "C" fn(u64, *mut u64);

const PAGE: usize = 0x1000;
const KEPT_XMM: u8 = 6;

pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    let [0xE8, a, b, c, d, ..] = *code else { return false };
    let rel = i64::from(i32::from_le_bytes([a, b, c, d]));
    (site as i64).wrapping_add(5).wrapping_add(rel) == target as i64
}

fn thunk_code(before: Before, replaced: &[u8], next: usize) -> Vec<u8> {
    let mut asm = Asm::default();
    asm.pushf();
    for reg in [RAX, RCX, RDX, R8, R9, R10, R11] {
        asm.push(reg);
    }
    asm.mov(RAX, RSP).push(RBX).mov(RBX, RAX).align_rsp().sub_rsp(0x20 + 16 * u32::from(KEPT_XMM));
    for xmm in 0..KEPT_XMM {
        asm.store_xmm(RSP, 0x20 + 16 * xmm as i8, xmm);
    }
    asm.mov(RCX, RBX).mov_imm64(RAX, before as usize as u64).call_reg(RAX);
    for xmm in 0..KEPT_XMM {
        asm.load_xmm(xmm, RSP, 0x20 + 16 * xmm as i8);
    }
    asm.lea(RSP, RBX, -8).pop(RBX);
    for reg in [R11, R10, R9, R8, RDX, RCX, RAX] {
        asm.pop(reg);
    }
    asm.popf().raw(replaced).jmp_abs(next as u64);
    asm.code().to_vec()
}

fn place_page(near: usize, code: &[u8]) -> anyhow::Result<usize> {
    if code.len() > PAGE {
        bail!("hook thunk too large");
    }
    let page = crate::tls::alloc_near_page(near, 0)? as usize;
    unsafe {
        std::slice::from_raw_parts_mut(page as *mut u8, code.len()).copy_from_slice(code);
        crate::tls::seal(page, PAGE)
    }
    .map_err(|e| anyhow!("VirtualProtect(hook thunk) failed: {e}"))?;
    Ok(page)
}

fn rel32(from: usize, to: usize) -> anyhow::Result<[u8; 4]> {
    let distance = (to as i64).wrapping_sub(from as i64 + 5);
    i32::try_from(distance).map(i32::to_le_bytes).ok().context("hook thunk out of rel32 reach")
}

unsafe fn write_code(at: usize, bytes: &[u8]) -> anyhow::Result<()> {
    let copy = || unsafe { std::slice::from_raw_parts_mut(at as *mut u8, bytes.len()) }.copy_from_slice(bytes);
    unsafe { crate::tls::while_writable(at, bytes.len(), copy) }.map_err(|e| anyhow!("VirtualProtect(code) failed: {e}"))
}

/// # Safety
/// `site` holds five bytes of mapped guest code that no thread runs.
pub unsafe fn redirect_call(site: usize, target: usize, before: Before) -> anyhow::Result<()> {
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) }.to_vec();
    if !is_call_to(&found, site, target) {
        bail!("bytes at {site:#x} are {found:02x?}, not a call to {target:#x}");
    }
    let thunk = place_page(site, &thunk_code(before, &[], target))?;
    let mut call = [0xE8, 0, 0, 0, 0];
    call[1..].copy_from_slice(&rel32(site, thunk)?);
    unsafe { write_code(site, &call) }
}

/// # Safety
/// `entry` holds `prologue.len()` bytes of mapped guest code that no thread runs, no branch
/// enters, and that run the same anywhere.
pub unsafe fn hook_entry(entry: usize, prologue: &[u8], before: Before) -> anyhow::Result<()> {
    if prologue.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", prologue.len());
    }
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len()) }.to_vec();
    if found != prologue {
        bail!("bytes at {entry:#x} are {found:02x?}, expected {prologue:02x?}");
    }
    let thunk = place_page(entry, &thunk_code(before, prologue, entry + prologue.len()))?;
    let mut jump = vec![0x90; prologue.len()];
    jump[0] = 0xE9;
    jump[1..5].copy_from_slice(&rel32(entry, thunk)?);
    unsafe { write_code(entry, &jump) }
}

static STUBS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

pub fn after_stub(after: After) -> anyhow::Result<usize> {
    let routine = after as usize;
    let mut stubs = STUBS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, stub)) = stubs.iter().find(|(r, _)| *r == routine) {
        return Ok(stub);
    }
    let near = stubs.last().map_or(routine, |&(_, stub)| stub);
    let mut asm = Asm::default();
    asm.sub_rsp(8).push(RAX).sub_rsp(0x30).store_xmm(RSP, 0x20, 0);
    asm.mov(RCX, RAX).lea(RDX, RSP, 0x38).mov_imm64(RAX, routine as u64).call_reg(RAX);
    asm.load_xmm(0, RSP, 0x20).add_rsp(0x30).pop(RAX).ret();
    let stub = place_page(near, asm.code())?;
    stubs.push((routine, stub));
    Ok(stub)
}
