// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use super::super::Pick;
use super::model::Item;

pub(in crate::settings) const SETTLE: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub(in crate::settings) struct Staged {
    picks: Vec<(usize, Pick)>,
    rows: Vec<(Item, usize)>,
    last: Option<Instant>,
}

impl Staged {
    pub(in crate::settings) fn get(&self, i: usize) -> Option<Pick> {
        self.picks.iter().find(|(o, _)| *o == i).map(|&(_, pick)| pick)
    }

    pub(in crate::settings) fn put(&mut self, i: usize, to: Pick, in_force: Pick, at: Instant) {
        self.picks.retain(|(o, _)| *o != i);
        if to != in_force {
            self.picks.push((i, to));
        }
        self.last = Some(at);
    }

    pub(super) fn row(&self, item: Item) -> Option<usize> {
        self.rows.iter().find(|(o, _)| *o == item).map(|&(_, k)| k)
    }

    pub(super) fn put_row(&mut self, item: Item, to: usize, in_force: usize, at: Instant) {
        self.rows.retain(|(o, _)| *o != item);
        if to != in_force {
            self.rows.push((item, to));
        }
        self.last = Some(at);
    }

    pub(in crate::settings) fn waiting(&self) -> bool {
        !self.picks.is_empty() || !self.rows.is_empty()
    }

    pub(in crate::settings) fn count(&self) -> usize {
        self.picks.len() + self.rows.len()
    }

    pub(super) fn rows(&self) -> impl Iterator<Item = (Item, usize)> + '_ {
        self.rows.iter().copied()
    }

    #[cfg(test)]
    pub(super) fn take_rows(&mut self) -> Vec<(Item, usize)> {
        std::mem::take(&mut self.rows)
    }

    pub(in crate::settings) fn clear(&mut self) {
        self.picks.clear();
        self.rows.clear();
        self.last = None;
    }

    pub(in crate::settings) fn due(&self, now: Instant) -> bool {
        !self.picks.is_empty() && self.last.is_some_and(|last| now.saturating_duration_since(last) >= SETTLE)
    }

    pub(super) fn pending(&self) -> impl Iterator<Item = (usize, Pick)> + '_ {
        self.picks.iter().copied()
    }

    pub(in crate::settings) fn take(&mut self) -> Vec<(usize, Pick)> {
        if self.rows.is_empty() {
            self.last = None;
        }
        std::mem::take(&mut self.picks)
    }
}
