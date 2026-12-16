// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::DetourError;

pub const JNE_REL8: u8 = 0x75;
pub const JMP_REL8: u8 = 0xEB;

static SWITCHING: Mutex<()> = Mutex::new(());

const fn opcode(always: bool) -> u8 {
    if always { JMP_REL8 } else { JNE_REL8 }
}

/// # Safety
/// `target` is mapped guest code whose two bytes there are one whole instruction, the title's
/// `JNE rel8` or the `JMP rel8` this function writes, that no branch enters at its second byte.
pub unsafe fn set_short_jump(target: usize, rel: u8, always: bool) -> Result<bool, DetourError> {
    let _one = SWITCHING.lock().unwrap_or_else(|e| e.into_inner());
    let now = unsafe { std::slice::from_raw_parts(target as *const u8, 2) };
    if now[1] != rel || !matches!(now[0], JNE_REL8 | JMP_REL8) {
        return Err(DetourError::OtherCode(target));
    }
    let wanted = opcode(always);
    if now[0] == wanted {
        return Ok(false);
    }
    unsafe {
        let mut before = 0u32;
        if VirtualProtect(target as *const _, 1, PAGE_EXECUTE_READWRITE, &mut before) == 0 {
            return Err(DetourError::Protect(target));
        }
        AtomicU8::from_ptr(target as *mut u8).store(wanted, Ordering::SeqCst);
        VirtualProtect(target as *const _, 1, before, &mut before);
        FlushInstructionCache(GetCurrentProcess(), target as *const _, 2);
    }
    Ok(true)
}
