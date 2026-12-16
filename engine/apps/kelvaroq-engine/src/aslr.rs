// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessMitigationPolicy, ProcessASLRPolicy,
};

fn effective() -> std::io::Result<(bool, bool)> {
    let mut flags = 0u32;
    let ok = unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            ProcessASLRPolicy,
            (&raw mut flags).cast(),
            size_of_val(&flags),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((flags & 1 != 0, flags & 4 != 0))
}

pub(crate) fn report() {
    match effective() {
        Ok((bottom_up, high_entropy)) => {
            tracing::info!(bottom_up, high_entropy, "ASLR: effective process policy");
            if !bottom_up || !high_entropy {
                tracing::warn!("ASLR: host allocations may compete for 32-bit addresses");
            }
        }
        Err(error) => tracing::warn!(%error, "ASLR: process policy unavailable"),
    }
}
