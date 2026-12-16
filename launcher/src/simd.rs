// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(windows)]
mod adapters;
#[cfg(windows)]
mod hardware;

#[cfg(target_arch = "x86_64")]
#[path = "simd_half.rs"]
mod simd_half;

#[cfg(target_arch = "x86_64")]
#[path = "simd_vector.rs"]
mod simd_vector;

#[cfg(target_arch = "x86_64")]
use std::arch::asm;

#[repr(C)]
pub struct FmaBlock {
    dst: [u32; 4],
    second: [u32; 4],
    third: [u32; 4],
    mxcsr: u32,
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[link(name = "ucrt")]
unsafe extern "C" {
    fn tanf(value: f32) -> f32;
    fn atan2f(y: f32, x: f32) -> f32;
    fn cosf(value: f32) -> f32;
    fn sinf(value: f32) -> f32;
    fn exp2f(value: f32) -> f32;
    fn acosf(value: f32) -> f32;
    fn asinf(value: f32) -> f32;
    fn atanf(value: f32) -> f32;
    fn cbrtf(value: f32) -> f32;
    fn ceilf(value: f32) -> f32;
    fn erff(value: f32) -> f32;
    fn expf(value: f32) -> f32;
    fn fmodf(first: f32, second: f32) -> f32;
    fn log10f(value: f32) -> f32;
    fn log2f(value: f32) -> f32;
    fn logf(value: f32) -> f32;
    fn nextafterf(first: f32, second: f32) -> f32;
    fn powf(first: f32, second: f32) -> f32;
    fn remainderf(first: f32, second: f32) -> f32;
    fn sinhf(value: f32) -> f32;
    fn _errno() -> *mut i32;
}

#[repr(C)]
pub struct MathF32 {
    value: u32,
    mxcsr: u32,
    error: i32,
}

/// # Safety
/// `state` must be aligned, initialized and writable for the whole call.
#[cfg(all(windows, target_arch = "x86_64"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kelvaroq_tanf(state: *mut MathF32) -> u32 {
    unsafe { kelvaroq_math_f32(0, 0, state) }
}

/// # Safety
/// `state` must be aligned, initialized and writable for the whole call.
#[cfg(all(windows, target_arch = "x86_64"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kelvaroq_math_f32(op: u32, second: u32, state: *mut MathF32) -> u32 {
    enum Operation {
        Unary(unsafe extern "C" fn(f32) -> f32),
        Binary(unsafe extern "C" fn(f32, f32) -> f32),
    }
    use Operation::{Binary, Unary};
    const OPERATIONS: &[Operation] = &[
        Unary(tanf),
        Binary(atan2f),
        Unary(cosf),
        Unary(sinf),
        Unary(exp2f),
        Unary(acosf),
        Unary(asinf),
        Unary(atanf),
        Unary(cbrtf),
        Unary(ceilf),
        Unary(erff),
        Unary(expf),
        Binary(fmodf),
        Unary(log10f),
        Unary(log2f),
        Unary(logf),
        Binary(nextafterf),
        Binary(powf),
        Binary(remainderf),
        Unary(sinhf),
    ];
    let Some(state) = (unsafe { state.as_mut() }) else {
        return 1;
    };
    let Some(operation) = OPERATIONS.get(op as usize) else {
        return 1;
    };
    if state.mxcsr >> 16 != 0 || state.mxcsr & 0x1f80 != 0x1f80 {
        return 3;
    }
    let mut host_mxcsr = 0u32;
    unsafe {
        let errno = _errno();
        let saved_errno = *errno;
        *errno = 0;
        asm!("stmxcsr [{saved}]", "ldmxcsr [{guest}]",
             saved = in(reg) &mut host_mxcsr, guest = in(reg) &state.mxcsr,
             options(nostack, preserves_flags));
        let first = f32::from_bits(state.value);
        state.value = match operation {
            Unary(function) => function(first),
            Binary(function) => function(first, f32::from_bits(second)),
        }
        .to_bits();
        asm!("stmxcsr [{guest}]", "ldmxcsr [{saved}]",
             saved = in(reg) &host_mxcsr, guest = in(reg) &mut state.mxcsr,
             options(nostack, preserves_flags));
        state.error = *errno;
        *errno = saved_errno;
    }
    0
}

/// # Safety
/// `block` must point to a writable, aligned FmaBlock for the entire call.
#[cfg(target_arch = "x86_64")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kelvaroq_fma_ps(op: u32, block: *mut FmaBlock) -> u32 {
    let Some(block) = (unsafe { block.as_mut() }) else {
        return 1;
    };
    if !is_x86_feature_detected!("fma") || !is_x86_feature_detected!("avx") {
        return 2;
    }
    if block.mxcsr >> 16 != 0 || block.mxcsr & 0x1f80 != 0x1f80 {
        return 3;
    }
    let mut saved = 0u32;
    macro_rules! evaluate {
        ($instruction:literal) => {{
            unsafe {
                asm!(
                    "stmxcsr [{saved}]", "ldmxcsr [{control}]",
                    "vmovups xmm0, [{dst}]", "vmovups xmm1, [{second}]", "vmovups xmm2, [{third}]",
                    concat!($instruction, " xmm0, xmm1, xmm2"),
                    "vmovups [{dst}], xmm0", "stmxcsr [{control}]", "ldmxcsr [{saved}]",
                    saved = in(reg) &mut saved, control = in(reg) &mut block.mxcsr,
                    dst = in(reg) block.dst.as_mut_ptr(), second = in(reg) block.second.as_ptr(),
                    third = in(reg) block.third.as_ptr(),
                    out("xmm0") _, out("xmm1") _, out("xmm2") _, options(nostack, preserves_flags)
                );
            }
        }};
    }
    match op {
        0 => evaluate!("vfmadd132ps"),
        1 => evaluate!("vfmadd213ps"),
        2 => evaluate!("vfmadd231ps"),
        3 => evaluate!("vfmsub132ps"),
        4 => evaluate!("vfmsub213ps"),
        5 => evaluate!("vfmsub231ps"),
        6 => evaluate!("vfnmadd132ps"),
        7 => evaluate!("vfnmadd213ps"),
        8 => evaluate!("vfnmadd231ps"),
        9 => evaluate!("vfnmsub132ps"),
        10 => evaluate!("vfnmsub213ps"),
        11 => evaluate!("vfnmsub231ps"),
        _ => return 1,
    }
    0
}
