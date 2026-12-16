// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{KeyState, PadState, harness, mouse, prompts};
use crate::settings::{profile, profile_text};

pub(crate) fn forced() -> Option<bool> {
    static VALUE: LazyLock<Option<bool>> =
        LazyLock::new(|| profile_text::switch(&std::env::var("KELVAROQ_KBM_IGNORE").ok()?));
    if cfg!(test) { None } else { *VALUE }
}

static BLOCKED: AtomicBool = AtomicBool::new(false);

pub(crate) fn blocked() -> bool {
    BLOCKED.load(Ordering::Acquire)
}

fn should_block(connected: bool, ignore: bool, scripted_only: bool) -> bool {
    connected && ignore && !scripted_only
}

#[derive(Default)]
pub(super) struct Filter {
    ignored: bool,
    held: Vec<u8>,
}

impl Filter {
    pub(super) fn begin_poll(&mut self, connected: bool) {
        let ignore = connected && forced().unwrap_or_else(|| profile::current().ignore_kbm);
        let next = should_block(connected, ignore, harness::real_input_kept());
        if self.ignored == next {
            return;
        }
        self.ignored = next;
        if next {
            BLOCKED.store(true, Ordering::Release);
        }
        mouse::reset_input();
        prompts::reset_motion();
        if !next {
            BLOCKED.store(false, Ordering::Release);
        }
        mouse::refresh_cursor();
    }

    pub(super) fn route<T>(
        &mut self,
        keys: Vec<KeyState>,
        clicked: PadState,
        layer: impl FnOnce(Vec<KeyState>) -> (T, Vec<KeyState>),
    ) -> (T, Vec<KeyState>, PadState) {
        if self.ignored {
            self.held.clear();
            self.held.extend(keys.iter().map(|key| key.virtual_key));
        } else {
            self.held
                .retain(|vk| keys.iter().any(|key| key.virtual_key == *vk));
        }
        let (pads, mut keys) = layer(keys);
        if self.ignored {
            return (pads, Vec::new(), PadState::default());
        }
        if !self.held.is_empty() {
            keys.retain(|key| !self.held.contains(&key.virtual_key));
        }
        (pads, keys, clicked)
    }
}

fn keyboard_or_mouse(message: u32, raw_type: impl FnOnce() -> Option<u32>) -> bool {
    use windows_sys::Win32::UI::Input::{RIM_TYPEKEYBOARD, RIM_TYPEMOUSE};
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    match message {
        wm::WM_KEYDOWN..=wm::WM_UNICHAR | wm::WM_MOUSEMOVE..=wm::WM_MOUSEHWHEEL => true,
        wm::WM_INPUT => matches!(raw_type(), Some(RIM_TYPEMOUSE | RIM_TYPEKEYBOARD)),
        _ => false,
    }
}

pub(crate) fn keep_from_title(message: u32, lparam: isize) -> bool {
    use windows_sys::Win32::UI::Input::{GetRawInputData, HRAWINPUT, RAWINPUTHEADER, RID_HEADER};

    blocked()
        && keyboard_or_mouse(message, || {
            let mut header = RAWINPUTHEADER::default();
            let size = size_of::<RAWINPUTHEADER>() as u32;
            let mut bytes = size;
            let read = unsafe {
                GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_HEADER,
                    std::ptr::from_mut(&mut header).cast(),
                    &mut bytes,
                    size,
                )
            };
            (read == size).then_some(header.dwType)
        })
}
