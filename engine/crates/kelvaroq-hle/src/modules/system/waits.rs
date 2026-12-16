// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]

use crate::{HleModule, hle_export, runtime};
use std::sync::LazyLock;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading;

mod probe;

static BUDGET: LazyLock<u32> = LazyLock::new(|| {
    let value = std::env::var("KELVAROQ_WAIT_SPIN_US").unwrap_or_default();
    probe::budget(value.trim(), kelvaroq_gpu::platform::processors::usable)
});

#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_for_caller)
}

extern "system" fn sleep_for_caller(ms: u32, caller: usize) {
    let place = runtime::main_image()
        .and_then(|base| caller.checked_sub(base))
        .unwrap_or(0);
    kelvaroq_gpu::diag::frame_waits::time_guest_sleep(place, ms, || unsafe {
        windows_sys::Win32::System::Threading::Sleep(ms)
    });
}

extern "system" fn WaitForSingleObject(handle: HANDLE, ms: u32) -> u32 {
    probe::wait(*BUDGET, ms, false, |timeout| unsafe {
        Threading::WaitForSingleObject(handle, timeout)
    })
}

extern "system" fn WaitForSingleObjectEx(handle: HANDLE, ms: u32, alertable: i32) -> u32 {
    probe::wait(*BUDGET, ms, alertable != 0, |timeout| unsafe {
        Threading::WaitForSingleObjectEx(handle, timeout, alertable)
    })
}

fn imports(budget: u32) -> HleModule {
    let mut exports = vec![hle_export!(Sleep)];
    if budget != 0 {
        exports.extend([
            hle_export!(WaitForSingleObject),
            hle_export!(WaitForSingleObjectEx),
        ]);
    }
    HleModule {
        name: "waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports,
    }
}

pub(crate) fn module() -> HleModule {
    if *BUDGET != 0 {
        kelvaroq_gpu::diag::guest_waits::enable();
        tracing::info!(
            probe_us = *BUDGET,
            "guest single-object waits: probed before blocking (KELVAROQ_WAIT_SPIN_US=0: native waits, as before)"
        );
    } else {
        tracing::info!(
            "guest single-object waits: native imports (KELVAROQ_WAIT_SPIN_US is 0, or auto on fewer than 12 logical processors)"
        );
    }
    imports(*BUDGET)
}
