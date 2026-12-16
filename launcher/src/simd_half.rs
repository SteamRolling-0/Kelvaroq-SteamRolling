// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use std::arch::asm;

#[repr(C)]
pub struct HalfBlock {
    lanes: [u8; 32],
    mxcsr: u32,
}

/// # Safety
/// The caller supplies a writable, aligned and initialized `HalfBlock`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kelvaroq_half(op: u32, imm: u8, state: *mut HalfBlock) -> u32 {
    let Some(state) = (unsafe { state.as_mut() }) else {
        return 1;
    };
    if !is_x86_feature_detected!("avx") || !is_x86_feature_detected!("f16c") {
        return 2;
    }
    if state.mxcsr >> 16 != 0 || state.mxcsr & 0x1f80 != 0x1f80 {
        return 3;
    }
    let mut saved = 0u32;
    macro_rules! convert {
        ($instruction:literal) => {{
            unsafe {
                asm!(
                    "stmxcsr [{host}]", "ldmxcsr [{guest}]", "vmovups ymm0, [{lanes}]",
                    $instruction,
                    "vmovups [{lanes}], ymm0", "stmxcsr [{guest}]", "ldmxcsr [{host}]",
                    host = in(reg) &mut saved, guest = in(reg) &mut state.mxcsr,
                    lanes = in(reg) state.lanes.as_mut_ptr(),
                    out("ymm0") _, options(nostack, preserves_flags)
                );
            }
        }};
    }
    match op {
        0 => match imm & 7 {
            0 => convert!("vcvtps2ph xmm0, ymm0, 0"),
            1 => convert!("vcvtps2ph xmm0, ymm0, 1"),
            2 => convert!("vcvtps2ph xmm0, ymm0, 2"),
            3 => convert!("vcvtps2ph xmm0, ymm0, 3"),
            _ => convert!("vcvtps2ph xmm0, ymm0, 4"),
        },
        1 => convert!("vcvtph2ps ymm0, xmm0"),
        _ => return 1,
    }
    0
}
