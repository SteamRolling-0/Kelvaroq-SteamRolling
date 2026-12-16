// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::container::SigElement;

const SV_TARGET: u8 = 16;

pub(crate) const SLOTS: usize = 8;

pub(crate) fn compact_exports() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_COMPACT_EXPORTS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_COMPACT_EXPORTS").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_COMPACT_EXPORTS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn spread(cb_shader_mask: u32) -> bool {
    let enabled = (0..SLOTS).filter(|t| cb_shader_mask >> (4 * t) & 0xF != 0).fold(0u32, |m, t| m | 1 << t);
    enabled & (enabled + 1) != 0
}

pub(crate) fn elements(
    cb_shader_mask: u32,
    outputs: &[SigElement],
    exported: impl IntoIterator<Item = u8>,
) -> ([Option<usize>; SLOTS], bool) {
    let mut direct = [None; SLOTS];
    for (id, e) in outputs.iter().enumerate() {
        if e.kind == SV_TARGET
            && let Some(row) = e.row.and_then(|r| usize::try_from(r).ok()).filter(|&r| r < SLOTS)
        {
            direct[row].get_or_insert(id);
        }
    }
    let mut dense = [None; SLOTS];
    let mut enabled = 0;
    for target in (0..SLOTS).filter(|t| cb_shader_mask >> (4 * t) & 0xF != 0) {
        let Some(id) = direct[target] else {
            return (direct, false);
        };
        dense[enabled] = Some(id);
        enabled += 1;
    }
    let written = exported.into_iter().filter(|&s| usize::from(s) < SLOTS).fold(0u16, |m, s| m | 1 << s);
    let moved = (0..enabled).any(|slot| dense[slot] != direct[slot]);
    if written == (1u16 << enabled) - 1 && moved { (dense, true) } else { (direct, false) }
}
