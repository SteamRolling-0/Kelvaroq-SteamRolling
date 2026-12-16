// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU8, Ordering};

use super::ScreenRect;

const READY: u8 = 0;
const AWAY: u8 = 1;
const RETURNING: u8 = 2;

#[derive(Default)]
pub(super) struct Focus(AtomicU8);

#[cfg(windows)]
pub(super) static FOCUS: Focus = Focus(AtomicU8::new(READY));

impl Focus {
    pub(super) fn ready(&self) -> bool {
        self.0.load(Ordering::Acquire) == READY
    }

    pub(super) fn reset(&self) {
        self.0.store(READY, Ordering::Release);
    }

    pub(super) fn change(&self, front: bool) {
        if front {
            let _ = self
                .0
                .compare_exchange(AWAY, RETURNING, Ordering::AcqRel, Ordering::Acquire);
        } else {
            self.0.store(AWAY, Ordering::Release);
        }
    }

    pub(super) fn poll(
        &self,
        foreground: bool,
        reserved: bool,
        center: impl FnOnce() -> bool,
    ) -> bool {
        if !foreground {
            return false;
        }
        match self.0.load(Ordering::Acquire) {
            READY => true,
            RETURNING if reserved || center() => self
                .0
                .compare_exchange(RETURNING, READY, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            _ => false,
        }
    }
}

pub(super) fn center(client: ScreenRect, desktop: ScreenRect) -> Option<(i32, i32)> {
    let mid = |axis: usize| {
        let start = client[axis].max(desktop[axis]);
        let end = client[axis + 2].min(desktop[axis + 2]);
        let span = end.checked_sub(start)?;
        (span > 0).then(|| start + span / 2)
    };
    Some((mid(0)?, mid(1)?))
}

#[cfg(windows)]
fn recenter(mode: super::UiMode) -> bool {
    use super::{host, menus};
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    let hwnd = host::game();
    if hwnd.is_null() || unsafe { wm::IsIconic(hwnd) != 0 || wm::IsWindowVisible(hwnd) == 0 } {
        return false;
    }
    let Some(r) = host::client_on_screen(hwnd, false) else {
        return false;
    };
    let Some((x, y)) = center([r.left, r.top, r.right, r.bottom], host::desktop()) else {
        return false;
    };
    if FOCUS.0.load(Ordering::Acquire) != RETURNING || unsafe { wm::GetForegroundWindow() } != hwnd
    {
        return false;
    }
    if unsafe { wm::SetCursorPos(x, y) } != 0 {
        let size = (r.right - r.left, r.bottom - r.top);
        let norm = menus::norm_at(
            x - r.left,
            y - r.top,
            size,
            crate::display::interface_in_window(),
        );
        menus::recenter(mode, norm);
    }
    true
}

#[cfg(windows)]
pub(super) fn sample(foreground: bool, reserved: bool, mode: super::UiMode) -> bool {
    if !*super::FOCUS_RESTORE || FOCUS.ready() {
        return foreground;
    }
    let resumed = FOCUS.poll(foreground, reserved, || recenter(mode));
    if resumed {
        super::host::refresh_cursor();
    }
    resumed
}
