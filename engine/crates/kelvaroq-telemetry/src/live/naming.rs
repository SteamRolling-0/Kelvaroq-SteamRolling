// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;

use tracy_client::Client;

thread_local! {
    static TITLE_ASKED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn name_thread(label: &str) {
    let (name, _) = label.split_once('\0').unwrap_or((label, ""));
    Client::start().set_thread_name(name);
}

#[inline(always)]
pub(crate) fn name_guest_thread(label: &str) {
    if !TITLE_ASKED.get() {
        title_once(label);
    }
}

#[cold]
#[inline(never)]
fn title_once(label: &str) {
    TITLE_ASKED.set(true);
    if !carries_description() {
        name_thread(label);
    }
}

fn carries_description() -> bool {
    #[cfg(windows)]
    {
        win32::first_description_unit().is_some_and(|unit| unit != 0)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
mod win32 {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadDescription};

    pub(super) fn first_description_unit() -> Option<u16> {
        let mut text = core::ptr::null_mut::<u16>();
        let status = unsafe { GetThreadDescription(GetCurrentThread(), &mut text) };
        if status < 0 || text.is_null() {
            return None;
        }
        let unit = unsafe { text.read() };
        unsafe { LocalFree(text.cast()) };
        Some(unit)
    }
}
