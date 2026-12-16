// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt;

pub(crate) const ON: bool = false;

pub struct Location;

#[inline(always)]
pub(crate) fn connected() -> bool {
    false
}

#[inline(always)]
pub(crate) fn fine() -> bool {
    false
}

#[inline(always)]
pub(crate) fn frame_mark() {}

#[inline(always)]
pub(crate) fn wait_for_profiler() {}

#[inline(always)]
pub(crate) fn name_thread(_label: &str) {}

#[inline(always)]
pub(crate) fn name_guest_thread(_label: &str) {}

pub(crate) struct ZoneInner;

impl ZoneInner {
    #[inline(always)]
    pub(crate) fn idle() -> ZoneInner {
        ZoneInner
    }

    #[inline(always)]
    pub(crate) fn at(_site: &'static Location) -> ZoneInner {
        ZoneInner
    }

    #[inline(always)]
    pub(crate) fn named(_label: &str) -> ZoneInner {
        ZoneInner
    }

    #[inline(always)]
    pub(crate) fn records(&self) -> bool {
        false
    }

    #[inline(always)]
    pub(crate) fn attach_words(&self, _words: fmt::Arguments<'_>) {}

    #[inline(always)]
    pub(crate) fn attach_number(&self, _number: u64) {}
}

pub(crate) enum RowInner {}

impl RowInner {
    pub(crate) fn open(_label: &str, _ticks: i64, _ns_per_tick: f32) -> Option<RowInner> {
        None
    }

    #[inline(always)]
    pub(crate) fn resync(&self, _ticks: i64) {
        match *self {}
    }

    #[inline(always)]
    pub(crate) fn open_zone(&self, _label: &str, _ticks: i64) {
        match *self {}
    }

    #[inline(always)]
    pub(crate) fn close_zone(&self, _ticks: i64) {
        match *self {}
    }
}

pub mod macro_support {
    #[inline(always)]
    pub fn ignore_text(_words: core::fmt::Arguments<'_>) {}

    #[inline(always)]
    pub fn ignore_value(_value: f64) {}
}

#[doc(hidden)]
#[macro_export]
macro_rules! __for_build {
    (tracy: { $($tracy:tt)* } plain: { $($plain:tt)* }) => {
        { $($plain)* }
    };
}
