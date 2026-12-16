// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub fn switch_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    NotAsked,
    ReadNow,
    Placed,
}

pub fn generation_rect(rect: [u32; 4], own: [u32; 2], buffers: [u32; 2]) -> Option<[i32; 4]> {
    let fits = |start: u32, length: u32, limit: u32| {
        start.checked_add(length).is_some_and(|end| end <= limit)
    };
    let placed = rect[2..] == own[..] && own.iter().all(|&n| n > 0 && n <= i32::MAX as u32);
    (placed && fits(rect[0], rect[2], buffers[0]) && fits(rect[1], rect[3], buffers[1]))
        .then(|| rect.map(|v| v as i32))
}

pub fn hudless_fits(own: [u32; 2], buffers: [u32; 2]) -> bool {
    own == buffers
}

pub fn plan(
    asked: bool,
    read_now: bool,
    rect: [u32; 4],
    own: [u32; 2],
    buffers: [u32; 2],
) -> Result<[i32; 4], Plain> {
    if !asked {
        return Err(Plain::NotAsked);
    }
    if read_now {
        return Err(Plain::ReadNow);
    }
    generation_rect(rect, own, buffers).ok_or(Plain::Placed)
}
