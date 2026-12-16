// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::GuestFunction;

#[derive(Debug, Clone, Copy)]
pub struct MapCursorStage {
    pub cursor_px_site: usize,
    pub cursor_px: usize,
    pub viewport_cursor_site: usize,
    pub viewport_cursor: usize,
    pub hover_site: usize,
    pub hover: usize,
    pub pick_site: usize,
    pub pick: usize,
    pub world_site: usize,
    pub world: usize,
    pub cursor_get: GuestFunction,
    pub cursor_norm_get: GuestFunction,
    pub screen_source: GuestFunction,
    pub screen_size: GuestFunction,
}

impl MapCursorStage {
    pub const NORM_AT: u64 = 0xA8;
}
