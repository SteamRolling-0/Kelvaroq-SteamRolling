// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use std::arch::asm;

#[repr(C)]
pub struct Packed128 {
    first: [u32; 4],
    second: [u32; 4],
    mxcsr: u32,
}

/// # Safety
/// The caller must supply an initialized, aligned and writable `Packed128`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kelvaroq_packed128(op: u32, block: *mut Packed128) -> u32 {
    let Some(block) = (unsafe { block.as_mut() }) else {
        return 1;
    };
    if block.mxcsr >> 16 != 0 || block.mxcsr & 0x1f80 != 0x1f80 {
        return 3;
    }
    let mut saved = 0u32;
    macro_rules! evaluate {
        ($instruction:literal) => {{
            unsafe {
                asm!(
                    "stmxcsr [{saved}]", "ldmxcsr [{control}]",
                    "movups xmm0, [{first}]", "movups xmm1, [{second}]",
                    $instruction,
                    "movups [{first}], xmm0", "stmxcsr [{control}]", "ldmxcsr [{saved}]",
                    saved = in(reg) &mut saved, control = in(reg) &mut block.mxcsr,
                    first = in(reg) block.first.as_mut_ptr(), second = in(reg) block.second.as_ptr(),
                    out("xmm0") _, out("xmm1") _, options(nostack, preserves_flags)
                );
            }
        }};
    }
    match op {
        0 => evaluate!("cvtdq2ps xmm0, xmm0"),
        1 => evaluate!("subps xmm0, xmm1"),
        _ => return 1,
    }
    0
}
