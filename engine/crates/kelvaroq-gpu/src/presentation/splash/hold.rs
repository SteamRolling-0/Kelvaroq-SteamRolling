// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_SHOW, SW_SHOWNOACTIVATE, SetForegroundWindow, ShowWindow,
};
use windows::core::BOOL;

struct HoldState {
    holding: bool,
    window: usize,
}

static HOLD_STATE: Mutex<HoldState> = Mutex::new(HoldState { holding: false, window: 0 });
static HOLD_ACTIVE: AtomicBool = AtomicBool::new(false);

fn lock_hold() -> std::sync::MutexGuard<'static, HoldState> {
    HOLD_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn begin_hold() {
    let mut h = lock_hold();
    h.holding = true;
    HOLD_ACTIVE.store(true, Ordering::Release);
}

pub fn is_holding() -> bool {
    HOLD_ACTIVE.load(Ordering::Acquire)
}

fn adopting(window: usize, cloak: impl FnOnce() -> bool) -> bool {
    let mut h = lock_hold();
    if !h.holding || (h.window != 0 && h.window != window) {
        return false;
    }
    let cloaked = cloak();
    if cloaked {
        h.window = window;
    }
    cloaked
}

fn take_held_window() -> usize {
    let mut h = lock_hold();
    h.holding = false;
    HOLD_ACTIVE.store(false, Ordering::Release);
    std::mem::take(&mut h.window)
}

pub(crate) fn destroyed(hwnd: usize) {
    let mut h = lock_hold();
    if h.window == hwnd { h.window = 0; }
}

pub(crate) fn adopt(hwnd: HWND, shown: bool) {
    let held = adopting(hwnd.0 as usize, || cloak(hwnd, true));
    if held {
        tracing::info!("launch: the game's window made, held behind the launch window");
    }
    let hidden = crate::presentation::window::hidden();
    let concealed = hidden && (held || cloak(hwnd, true));
    if hidden && !concealed {
        tracing::warn!("window: the game's window could not be cloaked; it is left hidden");
    }
    if shown && (!hidden || concealed) {
        unsafe {
            let _ = ShowWindow(hwnd, if held || hidden { SW_SHOWNOACTIVATE } else { SW_SHOW });
        }
    }
}

pub(crate) fn cloak_for_good(hwnd: HWND) -> bool {
    cloak(hwnd, true)
}

pub fn end_hold() {
    let window = take_held_window();
    if window != 0 && !crate::presentation::window::hidden() {
        let hwnd = HWND(window as *mut _);
        cloak(hwnd, false);
        let focused = is_own_window(foreground());
        if focused {
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        }
        tracing::info!(focused, "launch: the game's window shown");
    }
}

fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub(crate) fn is_own_window(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    process == std::process::id()
}

fn cloak(hwnd: HWND, on: bool) -> bool {
    let value = BOOL::from(on);
    unsafe { DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, (&raw const value).cast(), size_of::<BOOL>() as u32).is_ok() }
}
