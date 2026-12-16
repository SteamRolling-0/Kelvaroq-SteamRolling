// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use super::ScreenRect;

pub(crate) const PACE: Duration = Duration::from_millis(1);

pub(crate) fn on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let on = switch_on(std::env::var("KELVAROQ_KBM_LEAN").ok().as_deref());
        tracing::info!(
            on,
            "mouse: captured, the cursor held on one pixel and raw input read in batches (KELVAROQ_KBM_LEAN=0: as in test.46)"
        );
        on
    });
    *ON
}

pub(crate) fn switch_on(value: Option<&str>) -> bool {
    !matches!(
        value.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

pub(crate) fn capture_clip(client: ScreenRect, desktop: ScreenRect, lean: bool) -> ScreenRect {
    if !lean {
        return client;
    }
    match super::focus::center(client, desktop) {
        Some((x, y)) => [x, y, x + 1, y + 1],
        None => client,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) reports: u32,
    pub(crate) motion: [i32; 2],
    pub(crate) travel: [u32; 2],
}

impl Batch {
    pub(crate) fn add(&mut self, dx: i32, dy: i32) {
        self.reports = self.reports.saturating_add(1);
        self.motion = [
            self.motion[0].wrapping_add(dx),
            self.motion[1].wrapping_add(dy),
        ];
        self.travel = [
            self.travel[0].saturating_add(dx.unsigned_abs()),
            self.travel[1].saturating_add(dy.unsigned_abs()),
        ];
    }

    pub(crate) fn read(&mut self, bytes: &[u8], count: u32) {
        use windows_sys::Win32::UI::Input::{
            MOUSE_MOVE_ABSOLUTE, RAWINPUTHEADER, RAWMOUSE, RIM_TYPEMOUSE,
        };
        let head = size_of::<RAWINPUTHEADER>();
        let body = size_of::<RAWMOUSE>();
        let mut at = 0usize;
        for _ in 0..count {
            let Some(header) = bytes.get(at..at.saturating_add(head)) else {
                return;
            };
            let header = unsafe { header.as_ptr().cast::<RAWINPUTHEADER>().read_unaligned() };
            let size = header.dwSize as usize;
            if size < head {
                return;
            }
            if header.dwType == RIM_TYPEMOUSE && size >= head + body {
                let Some(mouse) = bytes.get(at + head..at + head + body) else {
                    return;
                };
                let mouse = unsafe { mouse.as_ptr().cast::<RAWMOUSE>().read_unaligned() };
                if mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 {
                    self.add(mouse.lLastX, mouse.lLastY);
                }
            }
            at = at.saturating_add(size).saturating_add(7) & !7;
        }
    }
}

pub(crate) fn rest_after(woke: Instant, now: Instant, reports: u32) -> Option<Duration> {
    if reports == 0 {
        return None;
    }
    let spent = now.saturating_duration_since(woke);
    PACE.checked_sub(spent).filter(|rest| !rest.is_zero())
}
