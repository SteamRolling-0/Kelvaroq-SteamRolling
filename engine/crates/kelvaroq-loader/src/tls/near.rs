// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ptr::null;

use anyhow::bail;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{self as memory, MEM_COMMIT, MEM_RESERVE, PAGE_PROTECTION_FLAGS, VirtualAlloc};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const GRANULE: usize = 0x1_0000;
const PAGE: usize = 0x1000;
const ROUNDS: usize = 16_384;
const LARGEST_IMAGE: usize = 1 << 30;

pub(crate) fn alloc_near_bytes(base: usize, size: usize, len: usize) -> anyhow::Result<*mut u8> {
    if size >= LARGEST_IMAGE {
        bail!("image too large for a page of ours within rel32 reach");
    }
    let below_first = base.checked_sub(len.next_multiple_of(GRANULE));
    let above_first = base.checked_add(size).and_then(|end| end.checked_next_multiple_of(GRANULE));
    let try_at = |at: usize| {
        let got = unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT | MEM_RESERVE, memory::PAGE_READWRITE) };
        (!got.is_null()).then_some(got.cast::<u8>())
    };
    for k in 0..ROUNDS {
        let step = k * GRANULE;
        if let Some(got) = below_first.and_then(|b| b.checked_sub(step)).and_then(try_at) {
            return Ok(got);
        }
        if let Some(got) = above_first.and_then(|a| a.checked_add(step)).and_then(try_at) {
            return Ok(got);
        }
    }
    bail!("no free page near the image")
}

pub(crate) fn alloc_near_page(base: usize, size: usize) -> anyhow::Result<*mut u8> {
    alloc_near_bytes(base, size, PAGE)
}

pub(crate) enum BlockError {
    Commit(std::io::Error),
    Protect(std::io::Error),
}

pub(crate) fn executable_block(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<usize, BlockError> {
    let len = len.max(1).next_multiple_of(PAGE);
    let block = unsafe { VirtualAlloc(null(), len, MEM_COMMIT | MEM_RESERVE, memory::PAGE_READWRITE) };
    if block.is_null() {
        return Err(BlockError::Commit(std::io::Error::last_os_error()));
    }
    fill(unsafe { std::slice::from_raw_parts_mut(block.cast::<u8>(), len) });
    unsafe { seal(block as usize, len) }.map_err(BlockError::Protect)?;
    Ok(block as usize)
}

/// # Safety
/// The range is mapped memory whose protection may change.
pub(crate) unsafe fn reprotect(start: usize, len: usize, to: PAGE_PROTECTION_FLAGS) -> std::io::Result<PAGE_PROTECTION_FLAGS> {
    let mut had = 0;
    match unsafe { memory::VirtualProtect(start as *const _, len, to, &mut had) } {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(had),
    }
}

fn refresh(start: usize, len: usize) {
    unsafe { FlushInstructionCache(GetCurrentProcess(), start as *const _, len) };
}

/// # Safety
/// The range is memory the engine allocated, which no thread runs yet.
pub(crate) unsafe fn seal(start: usize, len: usize) -> std::io::Result<()> {
    unsafe { reprotect(start, len, memory::PAGE_EXECUTE_READ) }?;
    refresh(start, len);
    Ok(())
}

/// # Safety
/// The range is mapped code; what `change` writes there is the caller's to answer for.
pub(crate) unsafe fn while_writable<R>(start: usize, len: usize, change: impl FnOnce() -> R) -> std::io::Result<R> {
    let had = unsafe { reprotect(start, len, memory::PAGE_EXECUTE_READWRITE) }?;
    let result = change();
    let _ = unsafe { reprotect(start, len, had) };
    refresh(start, len);
    Ok(result)
}
