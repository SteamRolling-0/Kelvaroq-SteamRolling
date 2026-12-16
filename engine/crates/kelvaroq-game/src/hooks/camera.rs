// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CameraVignette {
    Aim,
    Speed,
}

#[derive(Clone, Copy, Debug)]
pub struct CameraGuard {
    pub state: CameraVignette,
    pub branch: u32,
    pub resume: u32,
}

impl CameraGuard {
    pub fn instructions(self, image_len: u32) -> Option<([u8; 2], [u8; 2])> {
        let span = self.resume.checked_sub(self.branch.checked_add(2)?)?;
        if self.resume >= image_len || !(1..=127).contains(&span) {
            return None;
        }
        let displacement = span as u8;
        Some(([0x75, displacement], [0xeb, displacement]))
    }
}
