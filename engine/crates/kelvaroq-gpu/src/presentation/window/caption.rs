// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::WindowsAndMessaging::{SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos};
use windows::core::{BOOL, w};

const ATTRIBUTES: [i32; 2] = [20, 19];

pub(crate) fn system_dark() -> bool {
    let mut light = 1u32;
    let mut size = size_of_val(&light) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && light == 0
}

pub(crate) fn choice(switch: Option<&str>, dark: impl FnOnce() -> bool) -> bool {
    match switch.map(str::trim) {
        Some("1") | Some("on") => true,
        Some("0") | Some("off") => false,
        _ => dark(),
    }
}

pub(crate) fn apply(hwnd: HWND, dark: bool) -> bool {
    let value = BOOL::from(dark);
    ATTRIBUTES.into_iter().any(|attribute| {
        unsafe { DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(attribute), (&raw const value).cast(), size_of::<BOOL>() as u32) }.is_ok()
    })
}

pub(crate) fn apply_theme(hwnd: HWND, redraw: bool) {
    let switch = std::env::var("KELVAROQ_DARK_CAPTION").ok();
    let dark = choice(switch.as_deref(), system_dark);
    let taken = apply(hwnd, dark);
    if taken && redraw {
        let _ = unsafe { SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED) };
    }
    tracing::info!(dark, taken, "window: caption follows the theme");
}
