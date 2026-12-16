// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::mem::offset_of;

use windows_sys::Win32::System::Diagnostics::Debug::CONTEXT;

pub(crate) const ARITHMETIC_FLAGS: u32 = 0x8D5;

const FIRST_GPR: usize = offset_of!(CONTEXT, Rax);
const _: () = assert!(
    offset_of!(CONTEXT, Rsp) == FIRST_GPR + 4 * 8
        && offset_of!(CONTEXT, R8) == FIRST_GPR + 8 * 8
        && offset_of!(CONTEXT, R15) == FIRST_GPR + 15 * 8
);

pub(crate) fn gpr(context: &mut CONTEXT, n: u8) -> &mut u64 {
    let at = FIRST_GPR + 8 * usize::from(n & 15);
    unsafe { &mut *std::ptr::from_mut(context).cast::<u8>().add(at).cast::<u64>() }
}

pub(crate) fn xmm(context: &CONTEXT, n: u8) -> (u64, u64) {
    let register = unsafe { context.Anonymous.FltSave.XmmRegisters[usize::from(n & 15)] };
    (register.Low, register.High as u64)
}

pub(crate) fn set_xmm(context: &mut CONTEXT, n: u8, low: u64, high: u64) {
    let register = unsafe { &mut context.Anonymous.FltSave.XmmRegisters[usize::from(n & 15)] };
    register.Low = low;
    register.High = high as i64;
}

pub(crate) fn compare_flags(a: u64, b: u64) -> u32 {
    let difference = a.wrapping_sub(b);
    let carry = a < b;
    let parity = (difference as u8).count_ones().is_multiple_of(2);
    let adjust = (a ^ b ^ difference) & 0x10 != 0;
    let zero = difference == 0;
    let sign = (difference as i64) < 0;
    let overflow = ((a ^ b) & (a ^ difference)) >> 63 != 0;
    [(carry, 0), (parity, 2), (adjust, 4), (zero, 6), (sign, 7), (overflow, 11)]
        .iter()
        .filter(|(set, _)| *set)
        .fold(0, |flags, (_, bit)| flags | 1 << bit)
}

fn field_mask(length: u8, index: u8) -> u64 {
    let length = u32::from(length & 63);
    let ones = if length == 0 { u64::MAX } else { (1u64 << length) - 1 };
    ones << (index & 63)
}

pub(crate) fn extract_field(value: u64, length: u8, index: u8) -> u64 {
    (value & field_mask(length, index)) >> (index & 63)
}

pub(crate) fn insert_field(target: u64, source: u64, length: u8, index: u8) -> u64 {
    let mask = field_mask(length, index);
    (target & !mask) | ((source << (index & 63)) & mask)
}
