// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const HOLD: Duration = Duration::from_millis(300);
pub(crate) const COUNTS: f32 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gauge {
    pub level: f32,
    pub open: bool,
    down_at: Option<Instant>,
    opened_by_press: bool,
}

impl Gauge {
    pub(crate) const fn new() -> Gauge {
        Gauge {
            level: 1.0,
            open: false,
            down_at: None,
            opened_by_press: false,
        }
    }

    pub(crate) fn key(&mut self, down: bool, now: Instant) {
        match (down, self.down_at) {
            (true, None) => {
                self.down_at = Some(now);
                self.opened_by_press = !self.open;
                self.open = true;
            }
            (false, Some(at)) => {
                self.down_at = None;
                let held = now.saturating_duration_since(at) >= HOLD;
                if held || !self.opened_by_press {
                    self.open = false;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn motion(&mut self, dy: i32) -> bool {
        if !self.open {
            return false;
        }
        self.level = (self.level - dy as f32 / COUNTS).clamp(0.0, 1.0);
        true
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.down_at = None;
    }
}

pub(crate) static GAUGE: Mutex<Gauge> = Mutex::new(Gauge::new());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, Gauge> {
    GAUGE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn takes_motion(_dx: i32, dy: i32) -> bool {
    if !super::serving() {
        return false;
    }
    let mut g = lock();
    let taken = g.motion(dy);
    if taken {
        show(&g);
    }
    taken
}

pub(crate) fn show(g: &Gauge) {
    kelvaroq_gpu::overlay::gauge::set(g.open.then_some(g.level));
}
