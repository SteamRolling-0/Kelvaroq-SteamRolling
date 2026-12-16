// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::GuestFunction;

#[derive(Debug, Clone, Copy)]
pub struct WideUiSites {
    pub view_update: GuestFunction,
    pub scale_mode_read: (usize, [u8; 10]),
    pub scale_mode_at: usize,
    pub viewport_at: usize,
    pub scissor_at: usize,
    pub viewport_flags_at: usize,
    pub canvas_layout: GuestFunction,
    pub design_site: usize,
    pub design_getter: usize,
    pub fit_at: usize,
    pub fit_cast: GuestFunction,
    pub fit_mode_at: usize,
    pub design_at: usize,
    pub own_design_at: usize,
}

pub const NO_BORDER: u32 = 3;
pub const SHOW_ALL: u32 = 1;
pub const STRETCH: u32 = 1;
pub const USE_SCISSOR: u32 = 4;
pub const DESIGN: [f32; 2] = [3840.0, 2160.0];
