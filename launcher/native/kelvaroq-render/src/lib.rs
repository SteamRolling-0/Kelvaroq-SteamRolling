// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod compare_slots;
pub mod dirty_ranges;
pub mod heap_ranges;
pub mod pacing;
#[cfg(windows)]
pub mod stats_ring;
pub mod residency;
pub mod shadow_bytes;
pub mod texel_rows;
pub mod upload_pool;
