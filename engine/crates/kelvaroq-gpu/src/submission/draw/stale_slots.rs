// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Was {
    Nothing,
    Window,
    Buffer,
}

#[derive(Default)]
pub(crate) struct Dropped {
    slots: HashSet<u32>,
}

impl Dropped {
    pub(crate) fn looks_at(
        &mut self,
        slot: u32,
        written: bool,
        held: impl FnOnce() -> Option<bool>,
    ) -> bool {
        if !self.slots.contains(&slot) {
            return true;
        }
        if !written && held() == Some(false) {
            return false;
        }
        self.slots.remove(&slot);
        true
    }

    pub(crate) fn drops(written: bool, was: Was, held: impl FnOnce() -> Option<bool>) -> bool {
        !written && was == Was::Buffer && held() == Some(false)
    }

    pub(crate) fn dropped(&mut self, slot: u32) {
        self.slots.insert(slot);
    }

    pub(crate) fn count(&self) -> usize {
        self.slots.len()
    }
}
