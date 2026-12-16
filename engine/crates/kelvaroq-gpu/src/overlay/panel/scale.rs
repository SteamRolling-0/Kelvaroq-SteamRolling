// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::ui::MARGIN;

pub(super) const FIRST_UNIT: [f32; 2] = [600.0, 820.0];

const SLACK: f32 = 0.98;

pub(super) fn requested(size: [u32; 2], dpi: Option<(u32, u32)>, factor: f32) -> f32 {
    let (dpi, client) = dpi.unwrap_or((96, size[1]));
    let stretch = if client > 0 {
        size[1] as f32 / client as f32
    } else {
        1.0
    };
    let wanted = dpi as f32 / 96.0 * stretch * factor.clamp(0.5, 2.0);
    (wanted * 4.0).round() / 4.0
}

pub(super) fn scale_for(
    size: [u32; 2],
    dpi: Option<(u32, u32)>,
    factor: f32,
    unit: [f32; 2],
) -> f32 {
    let fit = SLACK
        * (size[0] as f32 / (unit[0] + 2.0 * MARGIN))
            .min(size[1] as f32 / (unit[1] + 2.0 * MARGIN));
    let quarter = requested(size, dpi, factor);
    let s = if quarter <= fit {
        quarter
    } else {
        (fit * 4.0).floor() / 4.0
    };
    s.clamp(0.5, 4.0)
}
