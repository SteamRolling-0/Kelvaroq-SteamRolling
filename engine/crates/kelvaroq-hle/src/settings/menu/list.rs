// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_gpu::overlay::menu::{DROPDOWN_VISIBLE, Hit};

use super::super::Pick;
use super::{BACK, CLOSE, CONFIRM, DOWN, FIRST, LAST, NEXT_PAGE, PREV_PAGE, UP};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
    Choice(Pick),
    UltraQuality,
}

pub(super) struct Open {
    pub opt: usize,
    pub picks: Vec<Entry>,
    pub focus: usize,
    pub first: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Stay,
    Pick(Entry),
    Cancel,
    CloseMenu,
}

impl Open {
    pub(super) fn new(opt: usize, picks: Vec<Entry>, now: Entry) -> Open {
        let focus = picks.iter().position(|&pick| pick == now).unwrap_or(0);
        let mut open = Open { opt, picks, focus, first: 0 };
        open.first = focus.saturating_sub(DROPDOWN_VISIBLE / 2);
        open.reveal();
        open
    }

    pub(super) fn act(&mut self, act: u32) -> Step {
        if act & CLOSE != 0 {
            return Step::CloseMenu;
        }
        if act & BACK != 0 {
            return Step::Cancel;
        }
        if act & CONFIRM != 0 {
            return Step::Pick(self.picks[self.focus]);
        }
        let last = self.picks.len().saturating_sub(1) as i32;
        let at = self.focus as i32;
        let page = DROPDOWN_VISIBLE as i32;
        let to = if act & FIRST != 0 {
            0
        } else if act & LAST != 0 {
            last
        } else if act & UP != 0 {
            at - 1
        } else if act & DOWN != 0 {
            at + 1
        } else if act & PREV_PAGE != 0 {
            at - page
        } else if act & NEXT_PAGE != 0 {
            at + page
        } else {
            at
        };
        self.focus = to.clamp(0, last) as usize;
        self.reveal();
        Step::Stay
    }

    pub(super) fn click(&mut self, hit: Hit) -> Step {
        match hit {
            Hit::Entry(k) if k < self.picks.len() => {
                self.focus = k;
                Step::Pick(self.picks[k])
            }
            _ => Step::Cancel,
        }
    }

    pub(super) fn hover(&mut self, k: usize) -> bool {
        let moved = k < self.picks.len() && k != self.focus;
        if moved {
            self.focus = k;
        }
        moved
    }

    pub(super) fn wheel(&mut self, notches: i32) {
        let most = self.picks.len().saturating_sub(DROPDOWN_VISIBLE) as i32;
        self.first = (self.first as i32 - notches).clamp(0, most) as usize;
        self.focus = self.focus.clamp(self.first, (self.first + DROPDOWN_VISIBLE).min(self.picks.len()).saturating_sub(1));
    }

    fn reveal(&mut self) {
        let most = self.picks.len().saturating_sub(DROPDOWN_VISIBLE);
        self.first = self.first.clamp((self.focus + 1).saturating_sub(DROPDOWN_VISIBLE), self.focus).min(most);
    }
}
