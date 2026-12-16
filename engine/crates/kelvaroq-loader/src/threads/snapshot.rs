// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};

pub(crate) fn thread_ids_of(process: u32) -> Option<Vec<u32>> {
    let rows = Rows::take()?;
    let ids = rows
        .filter(|row| row.th32OwnerProcessID == process)
        .map(|row| row.th32ThreadID);
    Some(ids.collect())
}

struct Rows {
    snapshot: HANDLE,
    row: THREADENTRY32,
    started: bool,
}

impl Rows {
    fn take() -> Option<Rows> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut row: THREADENTRY32 = unsafe { std::mem::zeroed() };
        row.dwSize = size_of::<THREADENTRY32>() as u32;
        Some(Rows {
            snapshot,
            row,
            started: false,
        })
    }
}

impl Iterator for Rows {
    type Item = THREADENTRY32;

    fn next(&mut self) -> Option<THREADENTRY32> {
        let resumed = std::mem::replace(&mut self.started, true);
        let read = unsafe {
            if resumed {
                Thread32Next(self.snapshot, &mut self.row)
            } else {
                Thread32First(self.snapshot, &mut self.row)
            }
        };
        (read != 0).then_some(self.row)
    }
}

impl Drop for Rows {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.snapshot) };
    }
}
