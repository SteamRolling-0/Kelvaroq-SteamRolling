// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt;

use crate::Location;
use crate::backend::ZoneInner;

#[must_use = "the zone ends when it is dropped"]
pub struct Zone {
    inner: ZoneInner,
}

impl Zone {
    #[inline(always)]
    pub fn on(&self) -> bool {
        self.inner.records()
    }

    #[inline(always)]
    pub fn text(&self, words: fmt::Arguments<'_>) {
        self.inner.attach_words(words);
    }

    #[inline(always)]
    pub fn value(&self, number: u64) {
        self.inner.attach_number(number);
    }

    #[inline(always)]
    pub fn at(site: &'static Location) -> Zone {
        Zone { inner: ZoneInner::at(site) }
    }

    #[inline(always)]
    pub fn fine_at(site: &'static Location) -> Zone {
        let inner = if crate::fine() { ZoneInner::at(site) } else { ZoneInner::idle() };
        Zone { inner }
    }

    #[inline(always)]
    pub fn named(label: &str) -> Zone {
        Zone { inner: ZoneInner::named(label) }
    }

    #[inline(always)]
    pub fn off() -> Zone {
        Zone { inner: ZoneInner::idle() }
    }
}
