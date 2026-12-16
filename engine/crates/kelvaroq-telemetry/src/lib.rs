// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "tracy")]
mod live;
#[cfg(feature = "tracy")]
use crate::live as backend;

#[cfg(not(feature = "tracy"))]
mod idle;
#[cfg(not(feature = "tracy"))]
use crate::idle as backend;

pub mod counters;
pub mod frame_file;
pub mod frame_waits;
mod macros;
mod row;
pub mod submit_zones;
mod switch;
#[cfg(any(feature = "tracy", test))]
mod text;
mod zone;

pub use backend::Location;
pub use counters::{Counters, PerFrame, Spread, Tally};
#[doc(hidden)]
pub use backend::macro_support as __support;
pub use row::CardRow;
pub use zone::Zone;

pub const ON: bool = backend::ON;

#[inline(always)]
pub fn connected() -> bool {
    backend::connected()
}

#[inline(always)]
pub fn fine() -> bool {
    backend::fine()
}

#[inline(always)]
pub fn frame_mark() {
    backend::frame_mark();
}

pub fn wait_for_profiler() {
    backend::wait_for_profiler();
}

#[inline(always)]
pub fn thread_name(label: &str) {
    backend::name_thread(label);
}

#[inline(always)]
pub fn title_thread_name(label: &str) {
    backend::name_guest_thread(label);
}
