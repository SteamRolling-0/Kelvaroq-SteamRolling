// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::LazyLock;

use super::{FALLBACK, LEFT_STICK, PadState, RIGHT_STICK, prompts};
use crate::settings::padmap::PULL;

const CLICKS: u32 = LEFT_STICK | RIGHT_STICK;
const WINDOW_US: u64 = 32_000;

fn requested(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) static ENABLED: LazyLock<bool> = LazyLock::new(|| {
    let enabled = requested(std::env::var("KELVAROQ_INPUT_FOCUS_FIX").ok().as_deref());
    tracing::info!(enabled, "input: KELVAROQ_INPUT_FOCUS_FIX");
    enabled
});

#[derive(Default)]
pub(super) struct Pads {
    pub(super) chords: [Chord; FALLBACK + 1],
    mouse_stick: [f32; 2],
    motion_at: Option<u64>,
}

impl Pads {
    pub(super) fn mouse(&mut self, mouse: &PadState, now: u64) {
        let stick = [mouse.right_x, mouse.right_y];
        if self.mouse_stick != stick {
            self.mouse_stick = stick;
            self.motion_at = (!prompts::button_or_trigger(mouse)).then_some(now);
        }
    }

    pub(super) fn breaks_tie(&self, pad: &PadState, timestamp: u64) -> bool {
        self.motion_at == Some(timestamp) && prompts::button_or_trigger(pad)
    }
}

struct Press {
    sequence: u64,
    since: u64,
}

#[derive(Default)]
pub(super) struct Chord {
    down: bool,
    aimed: bool,
    unread: Option<Press>,
}

impl Chord {
    pub(super) fn poll(&mut self, pad: &mut PadState, sequence: u64, now: u64) {
        let down = pad.buttons & CLICKS == CLICKS;
        let aiming = pad.left_trigger >= PULL;
        if down && !self.down {
            self.unread = Some(Press {
                sequence: sequence + 1,
                since: now,
            });
        }
        let keep = down || (self.aimed && aiming);
        if !keep || pad.buttons & !CLICKS != 0 || pad.right_trigger >= PULL {
            self.unread = None;
        }
        self.aimed = aiming;
        if let Some(press) = &self.unread {
            if now.saturating_sub(press.since) >= WINDOW_US {
                self.unread = None;
            } else if !down {
                pad.buttons |= CLICKS;
            }
        }
        self.down = pad.buttons & CLICKS == CLICKS;
    }

    pub(super) fn delivered(&mut self, sequence: u64) {
        if self.unread.as_ref().is_some_and(|p| sequence >= p.sequence) {
            self.unread = None;
        }
    }

    pub(super) fn change_source(&mut self) {
        self.unread = None;
    }
}
