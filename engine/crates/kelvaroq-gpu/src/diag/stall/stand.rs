// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const STEP_MS: u64 = 5000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Due {
    pub(crate) warn: Option<u64>,
    pub(crate) notes: bool,
    pub(crate) stacks: bool,
}

pub(crate) struct Stand {
    frame: u64,
    since_ms: u64,
    said: u64,
    walked: bool,
}

impl Stand {
    pub(crate) const fn new(frame: u64, now_ms: u64) -> Stand {
        Stand {
            frame,
            since_ms: now_ms,
            said: 0,
            walked: false,
        }
    }

    pub(crate) fn stood_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.since_ms)
    }

    pub(crate) fn tick(&mut self, frame: u64, now_ms: u64) -> Due {
        if frame != self.frame {
            (self.frame, self.since_ms, self.said) = (frame, now_ms, 0);
            return Due::default();
        }
        let stood = self.stood_ms(now_ms);
        let step = stood / STEP_MS;
        if step <= self.said {
            return Due::default();
        }
        let first = self.said == 0;
        self.said = step;
        let stacks = step >= 2 && !self.walked;
        self.walked |= stacks;
        Due {
            warn: Some(stood),
            notes: first,
            stacks,
        }
    }
}
