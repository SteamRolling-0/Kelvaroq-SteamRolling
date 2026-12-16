// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static REPLACING: AtomicBool = AtomicBool::new(false);

fn jump_over(len: u64) -> Option<u16> {
    let distance = i8::try_from(len.checked_sub(2)?).ok()?;
    Some(u16::from_le_bytes([0xEB, distance as u8]))
}

/// # Safety
/// `at` starts an instruction of `len` bytes in the process's code.
pub(super) unsafe fn replace_with_jump(at: usize, len: u64) -> bool {
    let Some(jump) = jump_over(len) else { return false };
    if at & 7 > 6 || REPLACING.swap(true, Ordering::Acquire) {
        return false;
    }
    let word = at & !7;
    let shift = (at & 7) * 8;
    let swap_in = || {
        let cell = unsafe { AtomicU64::from_ptr(word as *mut u64) };
        let keep = !(0xFFFF_u64 << shift);
        let mut seen = cell.load(Ordering::Acquire);
        while let Err(now) =
            cell.compare_exchange_weak(seen, seen & keep | u64::from(jump) << shift, Ordering::AcqRel, Ordering::Acquire)
        {
            seen = now;
        }
    };
    let done = unsafe { crate::tls::while_writable(word, 8, swap_in) }.is_ok();
    REPLACING.store(false, Ordering::Release);
    done
}
