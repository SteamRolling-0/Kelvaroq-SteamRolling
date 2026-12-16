// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use anyhow::{Context as _, anyhow};

use crate::callhook::emit::Asm;

const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const TLS_RAW_START: usize = 0;
const TLS_RAW_END: usize = 8;
const TLS_INDEX_ADDRESS: usize = 16;
const TLS_ZERO_FILL: usize = 32;
const THUNK_SLOT: usize = 32;
const PAGE: usize = 0x1000;
const STACK_POINTER: u8 = 4;
const READ_LEN: usize = 9;
const NOP4: [u8; 4] = [0x0F, 0x1F, 0x40, 0x00];

/// # Safety
/// `base` is the executable `info` describes, mapped, and none of its code runs.
pub(crate) unsafe fn redirect(base: usize, info: &kelvaroq_image::Image) -> anyhow::Result<usize> {
    let Some(tls) = &info.tls else {
        return Ok(0);
    };
    let directory = base + tls.directory_rva as usize;
    let (index_at, index, block_len) = unsafe {
        let field = |at: usize| ((directory + at) as *const u64).read_unaligned();
        let index_at = field(TLS_INDEX_ADDRESS) as usize;
        let raw = field(TLS_RAW_END).saturating_sub(field(TLS_RAW_START));
        let zero_fill = ((directory + TLS_ZERO_FILL) as *const u32).read_unaligned();
        let index = (index_at as *const u32).read_unaligned();
        (index_at, index, raw as usize + zero_fill as usize)
    };
    super::remember(index, block_len);
    if index == 0 {
        return Ok(0);
    }

    let page = super::alloc_near_page(base, info.size_of_image as usize)? as usize;
    let thunks = thunk_page(index);
    unsafe {
        std::ptr::copy_nonoverlapping(thunks.as_ptr(), page as *mut u8, thunks.len());
        super::seal(page, PAGE)
    }
    .map_err(|e| anyhow!("VirtualProtect(TLS thunks) failed: {e}"))?;

    let mut patched = 0;
    for section in info.sections.iter().filter(|s| s.characteristics & SCN_MEM_EXECUTE != 0) {
        let start = base + section.rva as usize;
        let len = section.virtual_size as usize;
        patched += unsafe { rewrite_section(start, len, |reg| page + THUNK_SLOT * usize::from(reg)) }?;
    }
    unsafe { (index_at as *mut u32).write_volatile(0) };
    tracing::debug!(target: "kelvaroq_loader::tls", index, patched, "static TLS: redirected");
    Ok(patched)
}

fn thunk_page(index: u32) -> Vec<u8> {
    let offset = i32::try_from(u64::from(index) * 8).unwrap_or(i32::MAX);
    let mut page = vec![0xCC; 16 * THUNK_SLOT];
    for reg in 0..16u8 {
        let mut thunk = Asm::default();
        thunk.load_tls_array(reg).add_keeping_flags(reg, offset).ret();
        let at = usize::from(reg) * THUNK_SLOT;
        page[at..at + thunk.code().len()].copy_from_slice(thunk.code());
    }
    page
}

fn tls_read_register(code: &[u8]) -> Option<u8> {
    let [0x65, rex @ (0x48 | 0x4C), 0x8B, modrm, 0x25, 0x58, 0, 0, 0, ..] = *code else {
        return None;
    };
    if modrm & 0xC7 != 0x04 {
        return None;
    }
    let reg = ((modrm >> 3) & 7) | if rex == 0x4C { 8 } else { 0 };
    (reg != STACK_POINTER).then_some(reg)
}

unsafe fn rewrite_section(start: usize, len: usize, thunk: impl Fn(u8) -> usize) -> anyhow::Result<usize> {
    let rewrite = || calls_for_reads(unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) }, start, &thunk);
    unsafe { super::while_writable(start, len, rewrite) }.map_err(|e| anyhow!("VirtualProtect(code) failed: {e}"))?
}

fn calls_for_reads(code: &mut [u8], start: usize, thunk: &impl Fn(u8) -> usize) -> anyhow::Result<usize> {
    let mut count = 0;
    let mut at = 0;
    while at + READ_LEN <= code.len() {
        let Some(reg) = tls_read_register(&code[at..]) else {
            at += 1;
            continue;
        };
        let after_call = (start + at + 5) as i64;
        let rel = i32::try_from(thunk(reg) as i64 - after_call).context("TLS thunk out of rel32 reach")?;
        let read = &mut code[at..at + READ_LEN];
        read[0] = 0xE8;
        read[1..5].copy_from_slice(&rel.to_le_bytes());
        read[5..].copy_from_slice(&NOP4);
        count += 1;
        at += READ_LEN;
    }
    Ok(count)
}
