// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

pub(super) const NAME: &str = r"Local\KelvaroqSettingsWrite";

pub(super) const WAIT: Duration = Duration::from_millis(2000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    Held,
    Abandoned,
    TimedOut,
    Failed,
}

fn taken_of(wait: u32) -> Taken {
    match wait {
        WAIT_OBJECT_0 => Taken::Held,
        WAIT_ABANDONED => Taken::Abandoned,
        WAIT_TIMEOUT => Taken::TimedOut,
        _ => Taken::Failed,
    }
}

pub(super) struct Held {
    handle: HANDLE,
    owned: bool,
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.handle.is_null() {
            return;
        }
        unsafe {
            if self.owned {
                ReleaseMutex(self.handle);
            }
            CloseHandle(self.handle);
        }
    }
}

pub(super) fn hold(file: &std::path::Path) -> Held {
    hold_named(NAME, WAIT, file)
}

fn hold_named(name: &str, wait: Duration, file: &std::path::Path) -> Held {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        tracing::warn!(
            "settings: the write lock {name} could not be made ({}); {} written without it",
            std::io::Error::last_os_error(),
            file.display()
        );
        return Held { handle, owned: false };
    }
    let ms = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
    let taken = taken_of(unsafe { WaitForSingleObject(handle, ms) });
    match taken {
        Taken::Held => {}
        Taken::Abandoned => tracing::info!(
            "settings: the write lock {name} was left by a program closed while it wrote; taken for {}",
            file.display()
        ),
        Taken::TimedOut => tracing::warn!(
            "settings: another program holds the write lock {name} after {} ms; {} written without it",
            wait.as_millis(),
            file.display()
        ),
        Taken::Failed => tracing::warn!(
            "settings: the wait for the write lock {name} failed ({}); {} written without it",
            std::io::Error::last_os_error(),
            file.display()
        ),
    }
    Held { handle, owned: matches!(taken, Taken::Held | Taken::Abandoned) }
}
