// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{LazyLock, Once};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;

const GRACE: Duration = Duration::from_secs(3);

pub(super) struct Window {
    handles: Vec<usize>,
    deadline: Option<Instant>,
    monitor: bool,
}

impl Window {
    pub(super) fn new(monitor: bool) -> Self {
        Self {
            handles: Vec::new(),
            deadline: None,
            monitor,
        }
    }

    pub(super) fn current(&self) -> Option<usize> {
        self.handles.first().copied()
    }

    pub(super) fn adopt(&mut self, handle: usize, placed: bool) -> bool {
        let first = self.handles.is_empty();
        if (!self.monitor && (!first || !placed)) || handle == 0 || self.handles.contains(&handle) {
            return false;
        }
        self.handles.push(handle);
        self.deadline = None;
        first
    }

    pub(super) fn lost(&mut self, handle: usize, now: Instant) -> bool {
        let Some(index) = self.handles.iter().position(|&w| w == handle) else {
            return false;
        };
        self.handles.remove(index);
        if index == 0 {
            self.handles.retain(|&raw| valid(raw));
        }
        if self.handles.is_empty() {
            self.deadline = Some(now + GRACE);
        }
        index == 0
    }

    fn poll(&mut self, now: Instant) -> (Option<usize>, bool) {
        let previous = self.current();
        self.handles.retain(|&raw| valid(raw));
        if !self.handles.is_empty() {
            self.deadline = None;
        } else if previous.is_some() {
            self.deadline = Some(now + GRACE);
        }
        let due = self.handles.is_empty() && self.deadline.is_some_and(|end| now >= end);
        if due {
            self.deadline = None;
        }
        (previous.filter(|&h| Some(h) != self.current()), due)
    }
}

fn valid(raw: usize) -> bool {
    let hwnd = HWND(raw as *mut _);
    unsafe { IsWindow(Some(hwnd)) }.as_bool() && crate::presentation::splash::is_own_window(hwnd)
}

fn watch_window(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) static ENABLED: LazyLock<bool> =
    LazyLock::new(|| watch_window(std::env::var("KELVAROQ_WINDOW_GONE_EXIT").ok().as_deref()));

pub fn on_window_gone(exit: fn()) {
    static START: Once = Once::new();
    if !*ENABLED {
        return;
    }
    START.call_once(|| {
        let worker = std::thread::Builder::new()
            .name("kelvaroq-window-gone".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    let (vanished, due) = {
                        let mut windows = super::GAME.lock().unwrap_or_else(|e| e.into_inner());
                        let (vanished, due) = windows.poll(Instant::now());
                        if due {
                            exit();
                        }
                        (vanished, due)
                    };
                    if let Some(raw) = vanished {
                        crate::presentation::splash::destroyed(raw);
                    }
                    if due {
                        break;
                    }
                }
            });
        if let Err(error) = worker {
            tracing::warn!(%error, "window monitor could not start");
        }
    });
}
