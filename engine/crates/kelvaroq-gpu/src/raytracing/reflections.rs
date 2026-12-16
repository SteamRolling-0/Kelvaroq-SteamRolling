// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::device::console::Console;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direct {
    FixedUltra,
    AllLevels,
}

impl Direct {
    pub fn for_start(full: Option<&str>, fix: Option<&str>, fixed_ultra: bool) -> Option<Self> {
        if full.map(str::trim) == Some("1") {
            Some(Self::AllLevels)
        } else if fixed_ultra && fix.map(str::trim) != Some("0") {
            Some(Self::FixedUltra)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub shifts: [[u32; 3]; 4],
    pub upscale: u8,
}

impl Grid {
    pub fn direct(self, console: Console, mode: Direct) -> Option<Self> {
        if console != Console::SeriesX
            || self.upscale != 1
            || self.shifts != [[1; 3], [1; 3], [1; 3], [0; 3]]
        {
            return None;
        }
        let shifts = match mode {
            Direct::FixedUltra => self.shifts,
            Direct::AllLevels => [self.shifts[3]; 4],
        };
        Some(Self { shifts, upscale: 0 })
    }
}

pub fn detach_borrowed(first: &mut [usize; 2], second: [usize; 2]) {
    if *first == second {
        *first = [0; 2];
    }
}
