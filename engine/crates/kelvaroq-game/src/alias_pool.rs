// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const PAGE: u64 = 0x1_0000;
pub const ALIAS_PAGES_MOST: u32 = 0xFFFF;
pub const ALIAS_PAGES_LEAST: u32 = 0x8000;
pub const ALIAS_PAGES_DEFAULT: u32 = ALIAS_PAGES_MOST;

pub fn alias_pool_bytes(pages: u32) -> Option<u32> {
    pages.checked_mul(PAGE as u32)
}

pub fn alias_pages_of(value: Option<&str>) -> u32 {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else { return ALIAS_PAGES_DEFAULT };
    let parsed = match value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => value.parse::<u64>().ok(),
    };
    parsed.map_or(ALIAS_PAGES_DEFAULT, |n| {
        n.clamp(u64::from(ALIAS_PAGES_LEAST), u64::from(ALIAS_PAGES_MOST)) as u32
    })
}
