// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::host::HostList;

#[derive(Clone, Default)]
pub(super) struct Fills {
    ranges: Vec<(usize, usize)>,
    steps: usize,
    writes: u64,
}

impl Fills {
    pub(super) fn made(&mut self, list: &HostList, noted: &mut Vec<(usize, usize)>) {
        std::mem::swap(&mut self.ranges, noted);
        if !self.ranges.is_empty() {
            (self.steps, self.writes) = list.write_mark();
        }
    }

    pub(super) fn added(&mut self, list: &HostList, noted: &[(usize, usize)]) {
        if !noted.is_empty() {
            self.ranges.extend_from_slice(noted);
            (self.steps, self.writes) = list.write_mark();
        }
    }

    pub(super) fn clear(&mut self) {
        self.ranges.clear();
    }

    pub(super) fn quiet(&self, list: &HostList) -> bool {
        self.ranges.is_empty() || list.title_writes() == self.writes
    }

    pub(super) fn hold(&mut self, list: &HostList) -> bool {
        if self.quiet(list) {
            return true;
        }
        match list.writes_since(self.steps, &self.ranges) {
            Some(mark) => {
                (self.steps, self.writes) = mark;
                true
            }
            None => {
                crate::submission::tablefill::add(crate::submission::tablefill::N::Touched, 1);
                false
            }
        }
    }

    pub(super) fn room(&self) -> usize {
        self.ranges.capacity() * size_of::<(usize, usize)>()
    }

    pub(super) fn let_room_go(&mut self) {
        self.ranges = Vec::new();
    }
}
