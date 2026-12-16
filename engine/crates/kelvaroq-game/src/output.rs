// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const LISTED_OUTPUTS: [[u32; 2]; 5] = [[3840, 2160], [2560, 1440], [1920, 1080], [1664, 936], [1280, 720]];

pub const LEGACY_UI_SIZE: [u32; 2] = [3840, 2160];

pub const SURFACES: u64 = 2;

pub const MOST_LEFT: u64 = 0x1F_FFFF;

const TILE_BYTES: u64 = 0x1_0000;
const TILE_TEXELS: u32 = 128;

const POOL_STEP: u64 = 2 << 20;

pub const VERIFIED: &[(bool, [u32; 2])] = &[
    (false, [3840, 2160]),
    (false, [2560, 1440]),
    (false, [1920, 1080]),
    (false, [1664, 936]),
    (false, [1280, 720]),
    (true, [3840, 2160]),
    (true, [2560, 1440]),
    (true, [1920, 1080]),
    (true, [1664, 936]),
    (true, [1280, 720]),
];

pub fn recommended(series_s: bool, screen: [u32; 2]) -> [u32; 2] {
    LISTED_OUTPUTS
        .iter()
        .copied()
        .filter(|&[w, h]| w <= screen[0] && h <= screen[1] && (!series_s || h <= 1440) && verified(series_s, [w, h]))
        .max_by_key(|&[w, h]| w * h)
        .unwrap_or([1280, 720])
}

pub fn listed_inside(bounds: [u32; 2]) -> [u32; 2] {
    LISTED_OUTPUTS
        .into_iter()
        .find(|&[w, h]| w <= bounds[0] && h <= bounds[1])
        .unwrap_or([1280, 720])
}

pub fn recommended_mode(output: [u32; 2]) -> &'static str {
    if output[1] <= 1440 { "quality" } else { "performance" }
}

pub fn verified(series_s: bool, output: [u32; 2]) -> bool {
    VERIFIED.contains(&(series_s, output))
}

pub const fn console_output(series_s: bool) -> [u32; 2] {
    if series_s { [1920, 1080] } else { [3840, 2160] }
}

pub const fn surface_bytes(size: [u32; 2]) -> u64 {
    size[0].div_ceil(TILE_TEXELS) as u64 * size[1].div_ceil(TILE_TEXELS) as u64 * TILE_BYTES
}

pub fn legacy_ui(series_s: bool, output: [u32; 2]) -> bool {
    LISTED_OUTPUTS.contains(&output) && (series_s || output != console_output(false))
}

pub const fn count_used_bytes(legacy_ui: bool, output: [u32; 2]) -> u64 {
    let legacy = if legacy_ui { SURFACES * surface_bytes(LEGACY_UI_SIZE) } else { 0 };
    legacy + SURFACES * surface_bytes(output)
}

pub const fn size_pool(legacy_ui: bool, output: [u32; 2]) -> u32 {
    count_used_bytes(legacy_ui, output).next_multiple_of(POOL_STEP) as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiPoolLayout {
    pub output: [u32; 2],
    pub legacy_ui: bool,
    pub pool: u32,
}

impl UiPoolLayout {
    pub const fn count_used(&self) -> u64 {
        count_used_bytes(self.legacy_ui, self.output)
    }

    pub const fn count_spare(&self) -> Option<u64> {
        (self.pool as u64).checked_sub(self.count_used())
    }

    pub const fn starts(&self) -> bool {
        matches!(self.count_spare(), Some(left) if left <= MOST_LEFT)
    }
}

pub const fn stock(series_s: bool) -> UiPoolLayout {
    UiPoolLayout {
        output: console_output(series_s),
        legacy_ui: series_s,
        pool: if series_s { 0x520_0000 } else { 0x400_0000 },
    }
}

pub fn plan_ui_pool(series_s: bool, output: [u32; 2]) -> Option<UiPoolLayout> {
    if !LISTED_OUTPUTS.contains(&output) {
        return None;
    }
    let legacy_ui = legacy_ui(series_s, output);
    Some(UiPoolLayout { output, legacy_ui, pool: size_pool(legacy_ui, output) })
}

pub const fn wide_at(full: [u32; 2], lines: u32) -> [u32; 2] {
    if lines == 0 || full[1] == 0 || lines >= full[1] {
        return full;
    }
    let (w, h, n) = (full[0] as u64, full[1] as u64, lines as u64);
    [((w * n + 4 * h) / (8 * h) * 8) as u32, lines]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WideLayout {
    pub output: [u32; 2],
    pub stage: Option<[u32; 2]>,
    pub pool: u32,
}

impl WideLayout {
    pub const fn count_used(&self) -> u64 {
        let legacy = match self.stage {
            Some(stage) => SURFACES * surface_bytes(stage),
            None => 0,
        };
        legacy + SURFACES * surface_bytes(self.output)
    }

    pub const fn starts(&self) -> bool {
        match (self.pool as u64).checked_sub(self.count_used()) {
            Some(left) => left <= MOST_LEFT,
            None => false,
        }
    }
}

pub const fn plan_wide_pool(full: [u32; 2], output: [u32; 2]) -> WideLayout {
    let stage = if output[1] < full[1] { Some(full) } else { None };
    let mut layout = WideLayout { output, stage, pool: 0 };
    layout.pool = layout.count_used().next_multiple_of(POOL_STEP) as u32;
    layout
}

pub const fn centred_stage(full: [u32; 2]) -> [u32; 2] {
    let h = full[1] as u64;
    [((h * 16 + 36) / 72 * 8) as u32, full[1]]
}

pub const fn plan_centred_pool(full: [u32; 2], output: [u32; 2]) -> WideLayout {
    let mut layout = WideLayout {
        output,
        stage: Some(centred_stage(full)),
        pool: 0,
    };
    layout.pool = layout.count_used().next_multiple_of(POOL_STEP) as u32;
    layout
}
