// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::backend::RowInner;

pub struct CardRow {
    inner: RowInner,
}

impl CardRow {
    pub fn new(label: &str, ticks: i64, ns_per_tick: f32) -> Option<CardRow> {
        RowInner::open(label, ticks, ns_per_tick).map(|inner| CardRow { inner })
    }

    #[inline(always)]
    pub fn sync(&self, ticks: i64) {
        self.inner.resync(ticks);
    }

    #[inline(always)]
    pub fn begin(&self, label: &str, ticks: i64) {
        self.inner.open_zone(label, ticks);
    }

    #[inline(always)]
    pub fn end(&self, ticks: i64) {
        self.inner.close_zone(ticks);
    }
}
