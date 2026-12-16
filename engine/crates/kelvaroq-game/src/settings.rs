// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

include!("settings/generated_types.rs");
include!("settings/generated_values.rs");

const SIZE_RADIX: u32 = 1 << 16;

impl Target {
    pub const fn writes_guest_block(self) -> bool {
        self.describe_engine_default().is_none()
    }
}

pub const fn pack_size(width: u32, height: u32) -> f64 {
    width as f64 * SIZE_RADIX as f64 + height as f64
}

pub fn unpack_size(value: f64) -> (u32, u32) {
    let whole = value as u64;
    let radix = u64::from(SIZE_RADIX);
    ((whole / radix) as u32, (whole % radix) as u32)
}
