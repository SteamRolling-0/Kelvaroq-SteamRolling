// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod alias_pool;
pub mod free_list;
pub mod handle_map;
pub mod hooks;
#[doc(hidden)]
pub mod inflate;
pub mod mips;
pub mod output;
pub mod prompts;
pub mod settings;
pub mod sgd5;
pub mod subrender;
pub mod task_graph;
pub mod weather;

#[derive(Debug, Clone, Copy)]
pub struct GuestBuild {
    pub label: &'static str,
    pub blake3: &'static str,
}

pub const GUEST_BUILDS: &[GuestBuild] = &[];

pub fn identify_build(blake3_hex: &str) -> Option<&'static GuestBuild> {
    by_digest(GUEST_BUILDS, blake3_hex, |build| build.blake3)
}

pub(crate) fn by_digest<T>(entries: &'static [T], wanted: &str, digest: impl Fn(&T) -> &str) -> Option<&'static T> {
    entries.iter().find(|entry| digest(entry).eq_ignore_ascii_case(wanted))
}
